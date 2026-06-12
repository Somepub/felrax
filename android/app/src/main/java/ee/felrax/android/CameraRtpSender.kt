package ee.felrax.android

import android.annotation.SuppressLint
import android.content.Context
import android.hardware.camera2.*
import android.media.MediaCodec
import android.media.MediaCodecInfo
import android.media.MediaFormat
import android.media.MediaFormat.*
import android.net.wifi.WifiManager
import android.os.Handler
import android.os.HandlerThread
import android.os.PowerManager
import android.util.Log
import java.net.DatagramPacket
import java.net.InetAddress
import java.net.MulticastSocket
import java.util.Random

@SuppressLint("MissingPermission")
object CameraRtpSender {

    private const val TAG = "felrax-rtp"
    const val MULTICAST_GROUP = "239.1.1.100"
    const val RTP_PORT = 5004
    private const val MAX_PAYLOAD = 1200

    private var cameraThread: HandlerThread? = null
    private var cameraDevice: CameraDevice? = null
    private var captureSession: CameraCaptureSession? = null
    private var codec: MediaCodec? = null
    private var socket: MulticastSocket? = null
    private var encodeThread: Thread? = null
    private var multicastLock: WifiManager.MulticastLock? = null

    @Volatile var running = false
    private var fps = 15
    private var wakeLock: PowerManager.WakeLock? = null

    private var seqNum = 0
    private var rtpTs = 0L
    private val ssrc = Random().nextInt()
    private var spsNal: ByteArray? = null
    private var ppsNal: ByteArray? = null

    private val inetGroup: InetAddress = InetAddress.getByName(MULTICAST_GROUP)

    fun start(context: Context) {
        if (running) return
        running = true

        fps = CameraIrohSender.getTargetFps()
        val bitrate = CameraIrohSender.getTargetBitrate()
        val width = CameraIrohSender.getTargetWidth()
        val height = CameraIrohSender.getTargetHeight()
        val iframe = CameraIrohSender.getIFrameInterval()
        val cameraFacing = if (CameraIrohSender.isFrontCamera())
            CameraCharacteristics.LENS_FACING_FRONT
        else CameraCharacteristics.LENS_FACING_BACK
        Log.i(TAG, "RTP settings: ${width}x${height} @${fps}fps ${bitrate/1000}kbps")

        val wm = context.applicationContext
            .getSystemService(Context.WIFI_SERVICE) as WifiManager
        try {
            multicastLock = wm.createMulticastLock("felrax-rtp-send").also {
                it.setReferenceCounted(false)
                it.acquire()
            }
        } catch (e: SecurityException) {
            Log.e(TAG, "Multicast lock permission denied – add CHANGE_WIFI_MULTICAST_STATE", e)
            running = false
            return
        }

        val pm = context.getSystemService(Context.POWER_SERVICE) as PowerManager
        wakeLock = pm.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "felrax:rtp-camera")
        wakeLock?.acquire()

        val thread = HandlerThread("rtp-cam").also { it.start() }
        cameraThread = thread
        val handler = Handler(thread.looper)

        val format = createVideoFormat("video/avc", width, height).apply {
            setInteger(KEY_COLOR_FORMAT, MediaCodecInfo.CodecCapabilities.COLOR_FormatSurface)
            setInteger(KEY_BIT_RATE, bitrate)
            setInteger(KEY_FRAME_RATE, fps)
            setInteger(KEY_I_FRAME_INTERVAL, iframe)
        }
        val c = MediaCodec.createEncoderByType("video/avc")
        c.configure(format, null, null, MediaCodec.CONFIGURE_FLAG_ENCODE)
        val encoderSurface = c.createInputSurface()
        c.start()
        codec = c

        try {
            socket = MulticastSocket().also {
                it.timeToLive = 4
                // Enable loopback so receiver on same device sees multicast
                it.setOption(java.net.StandardSocketOptions.IP_MULTICAST_LOOP, true)
            }
        } catch (e: SecurityException) {
            Log.e(TAG, "Multicast socket permission denied", e)
            running = false
            return
        }

        encodeThread = Thread(::encodeLoop).also { it.name = "rtp-encode"; it.start() }

        val manager = context.getSystemService(Context.CAMERA_SERVICE) as CameraManager
        val cameraId = manager.cameraIdList.firstOrNull { id ->
            manager.getCameraCharacteristics(id)
                .get(CameraCharacteristics.LENS_FACING) == cameraFacing
        } ?: manager.cameraIdList.first()

        val chars = manager.getCameraCharacteristics(cameraId)
        val fpsRanges = chars.get(CameraCharacteristics.CONTROL_AE_AVAILABLE_TARGET_FPS_RANGES)
        val bestRange = fpsRanges
            ?.filter { it.upper <= fps && it.lower <= fps }
            ?.maxWithOrNull(compareBy({ it.upper }, { it.lower }))
            ?: fpsRanges?.minByOrNull { kotlin.math.abs(it.upper - fps) }
            ?: android.util.Range(30, 30)
        Log.i(TAG, "Camera $cameraId FPS range: $bestRange")

        try {
            manager.openCamera(cameraId, object : CameraDevice.StateCallback() {
                override fun onOpened(camera: CameraDevice) {
                    cameraDevice = camera
                    camera.createCaptureSession(listOf(encoderSurface),
                        object : CameraCaptureSession.StateCallback() {
                            override fun onConfigured(session: CameraCaptureSession) {
                                captureSession = session
                                val req = camera
                                    .createCaptureRequest(CameraDevice.TEMPLATE_RECORD)
                                    .apply {
                                        addTarget(encoderSurface)
                                        set(CaptureRequest.CONTROL_AE_TARGET_FPS_RANGE, bestRange)
                                    }.build()
                                session.setRepeatingRequest(req, null, handler)
                                Log.i(TAG, "RTP multicast: $MULTICAST_GROUP:$RTP_PORT")
                            }
                            override fun onConfigureFailed(s: CameraCaptureSession) {
                                Log.e(TAG, "configure failed"); running = false
                            }
                        }, handler)
                }
                override fun onDisconnected(c: CameraDevice) { c.close(); running = false }
                override fun onError(c: CameraDevice, e: Int) { c.close(); running = false }
            }, handler)
        } catch (e: SecurityException) {
            Log.e(TAG, "Camera permission denied", e)
            running = false
            return
        }
    }

    private fun encodeLoop() {
        val info = MediaCodec.BufferInfo()
        var frameCount = 0
        var lastLog = System.currentTimeMillis()
        while (running) {
            val idx = codec!!.dequeueOutputBuffer(info, 10_000L)
            if (idx < 0) continue
            val buf = codec!!.getOutputBuffer(idx)!!
            val data = ByteArray(info.size)
            buf.get(data)
            codec!!.releaseOutputBuffer(idx, false)

            if (info.flags and MediaCodec.BUFFER_FLAG_CODEC_CONFIG != 0) {
                extractSpsAndPps(data); continue
            }
            frameCount++
            val now = System.currentTimeMillis()
            if (now - lastLog > 5000) {
                Log.i(TAG, "RTP encodeLoop: $frameCount frames, fps=$fps")
                lastLog = now
            }
            val keyFrame = info.flags and MediaCodec.BUFFER_FLAG_KEY_FRAME != 0
            if (keyFrame) {
                spsNal?.let { CameraIrohSender.pushPreviewNal(it); sendNalUnit(it, false) }
                ppsNal?.let { CameraIrohSender.pushPreviewNal(it); sendNalUnit(it, false) }
            }
            val dataNals = splitAnnexB(data)
            for ((i, nal) in dataNals.withIndex()) {
                val isLastNal = i == dataNals.size - 1
                CameraIrohSender.pushPreviewNal(nal)
                sendNalUnit(nal, isLastNal)
            }
            rtpTs += 90_000L / fps
        }
    }

    private fun sendNalUnit(nal: ByteArray, marker: Boolean) {
        val sock = socket ?: return
        if (nal.isEmpty()) return
        if (nal.size <= MAX_PAYLOAD) {
            val pkt = ByteArray(12 + nal.size)
            writeRtpHdr(pkt, marker)
            nal.copyInto(pkt, 12)
            sock.send(DatagramPacket(pkt, pkt.size, inetGroup, RTP_PORT))
            seqNum++
        } else {
            val fuInd = (nal[0].toInt() and 0xE0 or 28).toByte()
            val nalType = nal[0].toInt() and 0x1F
            var offset = 1; var first = true
            while (offset < nal.size) {
                val chunk = minOf(MAX_PAYLOAD - 2, nal.size - offset)
                val last = offset + chunk >= nal.size
                val fuHdr = ((if (first) 0x80 else 0) or (if (last) 0x40 else 0) or nalType).toByte()
                val pkt = ByteArray(12 + 2 + chunk)
                writeRtpHdr(pkt, last && marker)
                pkt[12] = fuInd; pkt[13] = fuHdr
                nal.copyInto(pkt, 14, offset, offset + chunk)
                sock.send(DatagramPacket(pkt, pkt.size, inetGroup, RTP_PORT))
                seqNum++; offset += chunk; first = false
            }
        }
    }

    private fun writeRtpHdr(pkt: ByteArray, marker: Boolean) {
        pkt[0] = 0x80.toByte()
        pkt[1] = ((if (marker) 0x80 else 0) or 96).toByte()
        pkt[2] = (seqNum shr 8).toByte(); pkt[3] = seqNum.toByte()
        pkt[4] = (rtpTs shr 24).toByte(); pkt[5] = (rtpTs shr 16).toByte()
        pkt[6] = (rtpTs shr 8).toByte();  pkt[7] = rtpTs.toByte()
        pkt[8] = (ssrc shr 24).toByte();  pkt[9] = (ssrc shr 16).toByte()
        pkt[10] = (ssrc shr 8).toByte();  pkt[11] = ssrc.toByte()
    }

    private fun extractSpsAndPps(data: ByteArray) {
        for (nal in splitAnnexB(data)) when (nal[0].toInt() and 0x1F) {
            7 -> spsNal = nal; 8 -> ppsNal = nal
        }
    }

    private fun splitAnnexB(data: ByteArray): List<ByteArray> {
        val out = mutableListOf<ByteArray>()
        var start = -1; var i = 0
        while (i <= data.size - 3) {
            val sc3 = data[i] == 0.toByte() && data[i+1] == 0.toByte() && data[i+2] == 1.toByte()
            val sc4 = i+3 < data.size && sc3.not() && data[i] == 0.toByte() && data[i+1] == 0.toByte() && data[i+2] == 0.toByte() && data[i+3] == 1.toByte()
            if (sc3 || sc4) {
                if (start >= 0) out.add(data.sliceArray(start until i))
                start = if (sc4) i+4 else i+3; i = start
            } else i++
        }
        if (start >= 0 && start < data.size) out.add(data.sliceArray(start until data.size))
        return out.filter { it.isNotEmpty() }
    }

    fun stop() {
        running = false
        spsNal = null; ppsNal = null
        try { captureSession?.stopRepeating() } catch (_: Exception) {}
        try { captureSession?.close()         } catch (_: Exception) {}
        try { cameraDevice?.close()           } catch (_: Exception) {}
        try { codec?.stop(); codec?.release() } catch (_: Exception) {}
        try { socket?.close()                 } catch (_: Exception) {}
        multicastLock?.release(); multicastLock = null
        try { wakeLock?.release() } catch (_: Exception) {}
        wakeLock = null
        cameraThread?.quitSafely(); cameraThread = null
        Log.i(TAG, "RTP sender stopped")
    }
}

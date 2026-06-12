package ee.felrax.android

import android.annotation.SuppressLint
import android.content.Context
import android.hardware.camera2.*
import android.media.MediaCodec
import android.media.MediaCodecInfo
import android.media.MediaFormat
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
    private const val RTP_CLOCK = 90_000L
    private const val ENCODE_TIMEOUT_US = 10_000L
    private const val LOG_INTERVAL_MS = 5_000L
    private const val WAKE_LOCK_TIMEOUT_MS = 10L * 60 * 1000L

    private var thread: HandlerThread? = null
    private var session: StreamingSession? = null
    private var socket: MulticastSocket? = null
    private var encodeThread: Thread? = null
    private var multicastLock: WifiManager.MulticastLock? = null
    private var codec: MediaCodec? = null
    private var inputSurface: android.view.Surface? = null

    @Volatile var running = false
    private var cfg: CameraConfig? = null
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
        cfg = CameraConfig.load()
        val c = cfg!!
        Log.i(TAG, "RTP settings: ${c.width}x${c.height} @${c.fps}fps ${c.bitrate/1000}kbps")
        setupMulticast(context)
        acquireWakeLock(context)
        setupEncoder(c)
        setupCamera(context, c)
    }

    fun stop() {
        running = false
        spsNal = null; ppsNal = null
        val s = session; val t = thread
        session = null; thread = null
        safely { s?.captureSession?.stopRepeating() }
        safely { s?.captureSession?.close() }
        safely { s?.camera?.close() }
        safely { s?.codec?.stop(); s?.codec?.release() }
        safely { socket?.close() }
        multicastLock?.release(); multicastLock = null
        safely { wakeLock?.release() }; wakeLock = null
        t?.quitSafely()
        Log.i(TAG, "RTP sender stopped")
    }

    private fun setupMulticast(context: Context) {
        val wm = context.applicationContext.getSystemService(Context.WIFI_SERVICE) as WifiManager
        safely {
            multicastLock = wm.createMulticastLock("felrax-rtp-send").also {
                it.setReferenceCounted(false)
                it.acquire()
            }
        }
        safely { socket = MulticastSocket().also {
            it.timeToLive = 4
            it.setOption(java.net.StandardSocketOptions.IP_MULTICAST_LOOP, true)
        } }
    }

    private fun acquireWakeLock(context: Context) {
        val pm = context.getSystemService(Context.POWER_SERVICE) as PowerManager
        wakeLock = pm.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "felrax:rtp-camera")
        wakeLock?.acquire(WAKE_LOCK_TIMEOUT_MS)
    }

    private fun setupEncoder(cfg: CameraConfig) {
        val fmt = MediaFormat.createVideoFormat("video/avc", cfg.width, cfg.height).apply {
            setInteger(MediaFormat.KEY_COLOR_FORMAT, MediaCodecInfo.CodecCapabilities.COLOR_FormatSurface)
            setInteger(MediaFormat.KEY_BIT_RATE, cfg.bitrate)
            setInteger(MediaFormat.KEY_FRAME_RATE, cfg.fps)
            setInteger(MediaFormat.KEY_I_FRAME_INTERVAL, cfg.iFrameInterval)
        }
        val c = MediaCodec.createEncoderByType("video/avc")
        c.configure(fmt, null, null, MediaCodec.CONFIGURE_FLAG_ENCODE)
        inputSurface = c.createInputSurface()
        c.start()
        encodeThread = Thread(::encodeLoop).also { it.name = "rtp-encode"; it.start() }
        codec = c
    }

    private fun setupCamera(context: Context, cfg: CameraConfig) {
        val t = HandlerThread("rtp-cam").also { it.start() }
        thread = t; val handler = Handler(t.looper)
        val surface = inputSurface!!
        val cdc = codec!!
        val facing = if (cfg.frontCamera) CameraCharacteristics.LENS_FACING_FRONT
                     else CameraCharacteristics.LENS_FACING_BACK
        val mgr = context.getSystemService(Context.CAMERA_SERVICE) as CameraManager
        val camId = mgr.cameraIdList.firstOrNull { id ->
            mgr.getCameraCharacteristics(id).get(CameraCharacteristics.LENS_FACING) == facing
        } ?: mgr.cameraIdList.first()

        val chars = mgr.getCameraCharacteristics(camId)
        val fpsRanges = chars.get(CameraCharacteristics.CONTROL_AE_AVAILABLE_TARGET_FPS_RANGES)
        val bestRange = fpsRanges
            ?.filter { it.upper <= cfg.fps && it.lower <= cfg.fps }
            ?.maxWithOrNull(compareBy({ it.upper }, { it.lower }))
            ?: fpsRanges?.minByOrNull { kotlin.math.abs(it.upper - cfg.fps) }
            ?: android.util.Range(30, 30)
        Log.i(TAG, "Camera $camId FPS range: $bestRange")

        safely {
            mgr.openCamera(camId, object : CameraDevice.StateCallback() {
                override fun onOpened(camera: CameraDevice) {
                    camera.createCaptureSession(listOf(surface),
                        object : CameraCaptureSession.StateCallback() {
                            override fun onConfigured(s: CameraCaptureSession) {
                                session = StreamingSession(camera, s, cdc)
                                val req = camera.createCaptureRequest(CameraDevice.TEMPLATE_RECORD).apply {
                                    addTarget(surface)
                                    set(CaptureRequest.CONTROL_AE_TARGET_FPS_RANGE, bestRange)
                                }.build()
                                s.setRepeatingRequest(req, null, handler)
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
        }
    }

    private fun encodeLoop() {
        val info = MediaCodec.BufferInfo()
        var frameCount = 0
        var lastLog = System.currentTimeMillis()
        val fps = cfg?.fps ?: 15
        while (running) {
            val cdc = codec ?: break
            val idx = cdc.dequeueOutputBuffer(info, ENCODE_TIMEOUT_US)
            if (idx < 0) continue
            val data = ByteArray(info.size)
            cdc.getOutputBuffer(idx)!!.get(data)
            cdc.releaseOutputBuffer(idx, false)

            if (info.flags and MediaCodec.BUFFER_FLAG_CODEC_CONFIG != 0) {
                H264Utils.extractSpsPps(data, onSps = { spsNal = it }, onPps = { ppsNal = it })
                continue
            }
            frameCount++
            val now = System.currentTimeMillis()
            if (now - lastLog > LOG_INTERVAL_MS) {
                Log.i(TAG, "RTP encodeLoop: $frameCount frames, fps=$fps")
                lastLog = now
            }
            val keyFrame = info.flags and MediaCodec.BUFFER_FLAG_KEY_FRAME != 0
            if (keyFrame) {
                spsNal?.let { CameraIrohSender.pushPreviewNal(it); sendNalUnit(it, false) }
                ppsNal?.let { CameraIrohSender.pushPreviewNal(it); sendNalUnit(it, false) }
            }
            val nals = H264Utils.splitAnnexB(data)
            for ((i, nal) in nals.withIndex()) {
                CameraIrohSender.pushPreviewNal(nal)
                sendNalUnit(nal, i == nals.size - 1)
            }
            rtpTs += RTP_CLOCK / fps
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
}

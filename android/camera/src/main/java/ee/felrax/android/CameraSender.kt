package ee.felrax.android

import android.content.Context
import android.hardware.camera2.*
import android.media.MediaCodec
import android.media.MediaCodecInfo
import android.media.MediaFormat
import android.content.pm.PackageManager
import android.hardware.camera2.params.OutputConfiguration
import android.hardware.camera2.params.SessionConfiguration
import android.net.wifi.WifiManager
import android.os.Build
import android.os.Handler
import android.os.HandlerThread
import android.os.Looper
import android.os.PowerManager
import android.util.Log
import java.net.DatagramPacket
import java.net.InetAddress
import java.net.MulticastSocket
import java.util.Random
import java.util.concurrent.Executor

object CameraSender {

    enum class Mode { RTP_UDP, IROH }

    private const val TAG = "felrax-cam"
    private const val ENCODE_TIMEOUT_US = 10_000L
    private const val LOG_INTERVAL_MS = 5_000L
    private const val RTP_CLOCK = 90_000L
    private const val MAX_PAYLOAD = 1200
    const val MULTICAST_GROUP = "239.1.1.100"
    const val RTP_PORT = 5004
    private const val WAKE_LOCK_TIMEOUT_MS = 10L * 60 * 1000L
    private const val WAKE_LOCK_RENEW_INTERVAL_MS = 5L * 60 * 1000L

    private var thread: HandlerThread? = null
    private var session: StreamingSession? = null
    private var encodeThread: Thread? = null
    private var codec: MediaCodec? = null
    private var inputSurface: android.view.Surface? = null
    @Volatile var running = false
    private var wakeLock: PowerManager.WakeLock? = null
    private val wakeLockHandler = Handler(Looper.getMainLooper())
    private val renewWakeLock = object : Runnable {
        override fun run() {
            if (!running) return
            wakeLock?.acquire(WAKE_LOCK_TIMEOUT_MS)
            wakeLockHandler.postDelayed(this, WAKE_LOCK_RENEW_INTERVAL_MS)
        }
    }
    private var cfg: CameraConfig? = null
    private var mode: Mode = Mode.IROH
    private var spsNal: ByteArray? = null
    private var ppsNal: ByteArray? = null

    private var socket: MulticastSocket? = null
    private var multicastLock: WifiManager.MulticastLock? = null
    private var seqNum = 0
    private var rtpTs = 0L
    private val ssrc = Random().nextInt()
    private val inetGroup = InetAddress.getByName(MULTICAST_GROUP)

    @Volatile var nodeStarted = false

    @JvmStatic external fun startNode(): ByteArray?
    @JvmStatic external fun stopNode()
    @JvmStatic external fun sendNalNative(nal: ByteArray)
    @JvmStatic external fun getTargetFps(): Int
    @JvmStatic external fun getTargetBitrate(): Int
    @JvmStatic external fun getTargetWidth(): Int
    @JvmStatic external fun getTargetHeight(): Int
    @JvmStatic external fun getIFrameInterval(): Int
    @JvmStatic external fun isFrontCamera(): Boolean
    @JvmStatic external fun setMaxFps(maxFps: Int)
    @JvmStatic external fun pushPreviewNal(nal: ByteArray)
    @JvmStatic external fun storeDecoderClass(cls: Class<*>)

    fun start(context: Context, streamMode: Mode, uid: String = "") {
        if (running) return
        if (context.checkSelfPermission(android.Manifest.permission.CAMERA) != PackageManager.PERMISSION_GRANTED) {
            Log.w(TAG, "Camera start skipped; CAMERA permission is not granted")
            return
        }
        mode = streamMode
        running = true
        cfg = CameraConfig.load()
        val c = cfg!!
        Log.i(TAG, "Starting $mode: ${c.width}x${c.height} @${c.fps}fps ${c.bitrate/1000}kbps")

        if (mode == Mode.RTP_UDP) {
            setupMulticast(context)
        } else {
            announce(c, uid)
        }
        acquireWakeLock(context)
        setupEncoder(c)
        setupCamera(context, c)
    }

    fun stop() {
        running = false
        spsNal = null; ppsNal = null
        wakeLockHandler.removeCallbacks(renewWakeLock)
        safely { wakeLock?.release() }; wakeLock = null
        val s = session; val t = thread
        session = null; thread = null

        s?.let { safely { it.captureSession.stopRepeating() } }
        s?.let { safely { it.captureSession.close() } }
        s?.let { safely { it.camera.close() } }
        s?.let { safely { it.codec.stop(); it.codec.release() } }

        if (mode == Mode.RTP_UDP) {
            safely { socket?.close() }; socket = null
            multicastLock?.release(); multicastLock = null
        } else {
            if (nodeStarted) stopNode()
            nodeStarted = false
        }

        t?.quitSafely()
        Log.i(TAG, "Camera sender ($mode) stopped")
    }

    private fun announce(cfg: CameraConfig, uid: String) {
        val addrBytes = startNode() ?: run {
            Log.e(TAG, "node start failed"); running = false; return
        }
        nodeStarted = true
        Log.i(TAG, "iroh node started, addr=${addrBytes.size} bytes")
        val encoded = android.util.Base64.encodeToString(addrBytes, android.util.Base64.NO_WRAP)
        CameraCapture.sendWebRtcSignal(0, uid, "", encoded)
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
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                it.setOption(java.net.StandardSocketOptions.IP_MULTICAST_LOOP, true)
            }
        } }
    }

    private fun acquireWakeLock(context: Context) {
        val pm = context.getSystemService(Context.POWER_SERVICE) as PowerManager
        val tag = if (mode == Mode.RTP_UDP) "felrax:rtp-camera" else "felrax:camera"
        wakeLock = pm.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, tag)
        wakeLock?.setReferenceCounted(false)
        wakeLock?.acquire(WAKE_LOCK_TIMEOUT_MS)
        wakeLockHandler.postDelayed(renewWakeLock, WAKE_LOCK_RENEW_INTERVAL_MS)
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
        encodeThread = Thread(::encodeLoop).also { it.name = "cam-encode"; it.start() }
        codec = c
    }

    private fun setupCamera(context: Context, cfg: CameraConfig) {
        val t = HandlerThread("cam-capture").also { it.start() }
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
        Log.i(TAG, "Camera $camId FPS ranges: ${fpsRanges?.joinToString()}")
        val bestRange = fpsRanges
            ?.filter { it.upper <= cfg.fps && it.lower <= cfg.fps }
            ?.maxWithOrNull(compareBy({ it.upper }, { it.lower }))
            ?: fpsRanges?.minByOrNull { kotlin.math.abs(it.upper - cfg.fps) }
            ?: android.util.Range(30, 30)
        Log.i(TAG, "Using FPS range: $bestRange")
        setMaxFps(bestRange.upper)

        if (context.checkSelfPermission(android.Manifest.permission.CAMERA) != PackageManager.PERMISSION_GRANTED) {
            Log.w(TAG, "Camera permission was revoked before opening camera $camId")
            running = false
            return
        }

        safely {
            mgr.openCamera(camId, object : CameraDevice.StateCallback() {
                override fun onOpened(camera: CameraDevice) {
                    val stateCallback = object : CameraCaptureSession.StateCallback() {
                        override fun onConfigured(s: CameraCaptureSession) {
                            session = StreamingSession(camera, s, cdc)
                            val req = camera.createCaptureRequest(CameraDevice.TEMPLATE_RECORD).apply {
                                addTarget(surface)
                                set(CaptureRequest.CONTROL_AE_TARGET_FPS_RANGE, bestRange)
                            }.build()
                            s.setRepeatingRequest(req, null, handler)
                            Log.i(TAG, "$mode stream started")
                        }

                        override fun onConfigureFailed(s: CameraCaptureSession) {
                            Log.e(TAG, "configure failed")
                            running = false
                        }
                    }
                    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
                        camera.createCaptureSession(
                            SessionConfiguration(
                                SessionConfiguration.SESSION_REGULAR,
                                listOf(OutputConfiguration(surface)),
                                Executor { command -> handler.post(command) },
                                stateCallback,
                            ),
                        )
                    } else {
                        createLegacyCaptureSession(camera, surface, stateCallback, handler)
                    }
                }
                override fun onDisconnected(c: CameraDevice) { c.close(); running = false }
                override fun onError(c: CameraDevice, e: Int) { c.close(); running = false }
            }, handler)
        }
    }

    @Suppress("DEPRECATION")
    private fun createLegacyCaptureSession(
        camera: CameraDevice,
        surface: android.view.Surface,
        callback: CameraCaptureSession.StateCallback,
        handler: Handler,
    ) {
        camera.createCaptureSession(listOf(surface), callback, handler)
    }

    private fun encodeLoop() {
        val info = MediaCodec.BufferInfo()
        var frameCount = 0
        var stallCount = 0
        var lastLog = System.currentTimeMillis()
        val fps = cfg?.fps ?: 15
        while (running) {
            try {
                val cdc = codec ?: break
                val idx = cdc.dequeueOutputBuffer(info, ENCODE_TIMEOUT_US)
                if (idx < 0) {
                    if (mode == Mode.IROH && ++stallCount > 300) {
                        Log.w(TAG, "encode stalled: $stallCount attempts, $frameCount frames")
                        stallCount = 0
                    }
                    continue
                }
                stallCount = 0; frameCount++
                val now = System.currentTimeMillis()
                if (now - lastLog > LOG_INTERVAL_MS) {
                    Log.i(TAG, "encodeLoop: $frameCount frames")
                    lastLog = now
                }
                val data = ByteArray(info.size)
                cdc.getOutputBuffer(idx)!!.get(data)
                cdc.releaseOutputBuffer(idx, false)

                if (info.flags and MediaCodec.BUFFER_FLAG_CODEC_CONFIG != 0) {
                    H264Utils.extractSpsPps(data, onSps = { spsNal = it }, onPps = { ppsNal = it })
                    continue
                }
                val keyFrame = info.flags and MediaCodec.BUFFER_FLAG_KEY_FRAME != 0
                if (keyFrame) {
                    spsNal?.let { pushPreviewNal(it); sendNal(it) }
                    ppsNal?.let { pushPreviewNal(it); sendNal(it) }
                }
                for (nal in H264Utils.splitAnnexB(data)) {
                    pushPreviewNal(nal); sendNal(nal)
                }
                if (mode == Mode.RTP_UDP) {
                    rtpTs += RTP_CLOCK / fps
                }
            } catch (t: Throwable) {
                Log.e(TAG, "encodeLoop crashed: ${t.message}", t)
                running = false
            }
        }
    }

    private fun sendNal(nal: ByteArray) {
        if (nal.isEmpty()) return
        if (mode == Mode.IROH) {
            sendNalNative(nal)
        } else {
            sendNalUnit(nal)
        }
    }

    private fun sendNalUnit(nal: ByteArray) {
        val sock = socket ?: return
        if (nal.size <= MAX_PAYLOAD) {
            val pkt = ByteArray(12 + nal.size)
            writeRtpHdr(pkt, false)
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
                writeRtpHdr(pkt, last)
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

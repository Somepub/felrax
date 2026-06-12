package ee.felrax.android

import android.content.Context
import android.hardware.camera2.*
import android.media.MediaCodec
import android.media.MediaCodecInfo
import android.media.MediaFormat
import android.os.Handler
import android.os.HandlerThread
import android.os.PowerManager
import android.util.Log

object CameraIrohSender {
    private const val TAG = "felrax-iroh"
    private const val ENCODE_TIMEOUT_US = 10_000L
    private const val LOG_INTERVAL_MS = 5_000L
    private const val REBROADCAST_MS = 30_000L

    private var thread: HandlerThread? = null
    private var session: StreamingSession? = null
    private var encodeThread: Thread? = null
    private var codec: MediaCodec? = null
    private var inputSurface: android.view.Surface? = null

    @Volatile var running = false
    @Volatile var nodeStarted = false
    private var wakeLock: PowerManager.WakeLock? = null
    private var lastOfferTime = 0L
    private var streamUid: String = ""
    private var lastEncodedOffer: String = ""
    private var spsNal: ByteArray? = null
    private var ppsNal: ByteArray? = null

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

    fun start(context: Context, uid: String) {
        if (running) return
        running = true
        val cfg = CameraConfig.load()
        announce(cfg, uid)
        setupEncoder(cfg)
        setupCamera(context, cfg)
        acquireWakeLock(context)
    }

    fun stop() {
        running = false
        spsNal = null; ppsNal = null
        safely { wakeLock?.release() }; wakeLock = null
        val s = session; val t = thread; val nodeWasStarted = nodeStarted
        session = null; nodeStarted = false; thread = null
        Thread {
            s?.let { safely { it.captureSession.stopRepeating() } }
            s?.let { safely { it.captureSession.close() } }
            s?.let { safely { it.camera.close() } }
            s?.let { safely { it.codec.stop(); it.codec.release() } }
            if (nodeWasStarted) stopNode()
            t?.quitSafely()
            Log.i(TAG, "iroh sender stopped")
        }.start()
    }

    private fun announce(cfg: CameraConfig, uid: String) {
        val addrBytes = startNode() ?: run {
            Log.e(TAG, "node start failed"); running = false; return
        }
        nodeStarted = true
        Log.i(TAG, "iroh node started, addr=${addrBytes.size} bytes")
        val encoded = android.util.Base64.encodeToString(addrBytes, android.util.Base64.NO_WRAP)
        CameraCapture.sendWebRtcSignal(0, uid, "", encoded)
        streamUid = uid; lastEncodedOffer = encoded
        lastOfferTime = System.currentTimeMillis()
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
        encodeThread = Thread(::encodeLoop).also { it.name = "iroh-encode"; it.start() }
        codec = c
    }

    private fun setupCamera(context: Context, cfg: CameraConfig) {
        val t = HandlerThread("iroh-cam").also { it.start() }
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
        Log.i(TAG, "Camera $camId supported FPS ranges: ${fpsRanges?.joinToString()}")
        val bestRange = fpsRanges
            ?.filter { it.upper <= cfg.fps && it.lower <= cfg.fps }
            ?.maxWithOrNull(compareBy({ it.upper }, { it.lower }))
            ?: fpsRanges?.minByOrNull { kotlin.math.abs(it.upper - cfg.fps) }
            ?: android.util.Range(30, 30)
        Log.i(TAG, "Requested FPS: ${cfg.fps}, using range: $bestRange")
        setMaxFps(bestRange.upper)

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

    private fun acquireWakeLock(context: Context) {
        val pm = context.getSystemService(Context.POWER_SERVICE) as PowerManager
        wakeLock = pm.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "felrax:camera")
        wakeLock?.acquire()
    }

    private fun encodeLoop() {
        val info = MediaCodec.BufferInfo()
        var stallCount = 0; var frameCount = 0
        var lastLog = System.currentTimeMillis()
        while (running) {
            val cdc = codec ?: break
            val idx = cdc.dequeueOutputBuffer(info, ENCODE_TIMEOUT_US)
            if (idx < 0) {
                if (++stallCount > 300) {
                    Log.w(TAG, "encodeLoop stalled: ${stallCount} attempts, ${frameCount} frames")
                    stallCount = 0
                }
                continue
            }
            stallCount = 0; frameCount++
            val now = System.currentTimeMillis()
            if (now - lastLog > LOG_INTERVAL_MS) {
                Log.i(TAG, "encodeLoop: ${frameCount} frames")
                lastLog = now
                if (streamUid.isNotEmpty() && now - lastOfferTime > REBROADCAST_MS) {
                    lastOfferTime = now
                    CameraCapture.sendWebRtcSignal(0, streamUid, "", lastEncodedOffer)
                    Log.i(TAG, "re-broadcast IROH offer")
                }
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
        }
    }

    private fun sendNal(nal: ByteArray) {
        if (nal.isEmpty()) return
        sendNalNative(nal)
    }
}

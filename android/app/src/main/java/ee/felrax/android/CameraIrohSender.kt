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
    // Settings are stored in Rust via configure_iroh() and read via JNI below

    private var cameraThread: HandlerThread? = null
    private var cameraDevice: CameraDevice? = null
    private var captureSession: CameraCaptureSession? = null
    private var codec: MediaCodec? = null
    private var encodeThread: Thread? = null

    @Volatile var running = false
    @Volatile var nodeStarted = false
    private var wakeLock: PowerManager.WakeLock? = null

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

        // Read settings configured from Rust UI
        val targetFps = getTargetFps()
        val targetBitrate = getTargetBitrate()
        val targetWidth = getTargetWidth()
        val targetHeight = getTargetHeight()
        val cameraFacing = if (isFrontCamera()) CameraCharacteristics.LENS_FACING_FRONT
                          else CameraCharacteristics.LENS_FACING_BACK
        val iframeInterval = getIFrameInterval()

        val addrBytes = startNode()
        if (addrBytes == null) { Log.e(TAG, "node start failed"); running = false; return }
        nodeStarted = true
        Log.i(TAG, "iroh node started, addr=" + addrBytes.size + " bytes")

        // Send endpoint address to desktop via gRPC (base64-encoded)
        val encoded = android.util.Base64.encodeToString(addrBytes, android.util.Base64.NO_WRAP)
        CameraCapture.sendWebRtcSignal(0, uid, "", encoded)

        val thread = HandlerThread("iroh-cam").also { it.start() }
        cameraThread = thread
        val handler = Handler(thread.looper)

        val format = MediaFormat.createVideoFormat("video/avc", targetWidth, targetHeight).apply {
            setInteger(MediaFormat.KEY_COLOR_FORMAT, MediaCodecInfo.CodecCapabilities.COLOR_FormatSurface)
            setInteger(MediaFormat.KEY_BIT_RATE, targetBitrate)
            setInteger(MediaFormat.KEY_FRAME_RATE, targetFps)
            setInteger(MediaFormat.KEY_I_FRAME_INTERVAL, iframeInterval)
        }
        val c = MediaCodec.createEncoderByType("video/avc")
        c.configure(format, null, null, MediaCodec.CONFIGURE_FLAG_ENCODE)
        val surface = c.createInputSurface()
        c.start()
        codec = c

        encodeThread = Thread(::encodeLoop).also { it.name = "iroh-encode"; it.start() }

        val mgr = context.getSystemService(Context.CAMERA_SERVICE) as CameraManager
        val cameraId = mgr.cameraIdList.firstOrNull { id ->
            mgr.getCameraCharacteristics(id).get(CameraCharacteristics.LENS_FACING) ==
            cameraFacing
        } ?: mgr.cameraIdList.first()

        // Query supported FPS ranges and pick the best one
        val chars = mgr.getCameraCharacteristics(cameraId)
        val fpsRanges = chars.get(CameraCharacteristics.CONTROL_AE_AVAILABLE_TARGET_FPS_RANGES)
        Log.i(TAG, "Camera $cameraId supported FPS ranges: ${fpsRanges?.joinToString()}")

        // Find the best matching FPS range (prefer highest lower bound that matches target)
        val bestRange = fpsRanges
            ?.filter { it.upper <= targetFps && it.lower <= targetFps }
            ?.maxWithOrNull(compareBy({ it.upper }, { it.lower }))
            ?: fpsRanges?.minByOrNull { kotlin.math.abs(it.upper - targetFps) }
            ?: android.util.Range(30, 30)
        Log.i(TAG, "Requested FPS: $targetFps, using range: $bestRange")
        setMaxFps(bestRange.upper)

        mgr.openCamera(cameraId, object : CameraDevice.StateCallback() {
            override fun onOpened(camera: CameraDevice) {
                cameraDevice = camera
                camera.createCaptureSession(listOf(surface),
                    object : CameraCaptureSession.StateCallback() {
                        override fun onConfigured(s: CameraCaptureSession) {
                            captureSession = s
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

        // Keep CPU awake while streaming (prevents camera from stopping with screen off)
        val pm = context.getSystemService(Context.POWER_SERVICE) as PowerManager
        wakeLock = pm.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "felrax:camera")
        wakeLock?.acquire()
    }

    private fun encodeLoop() {
        val info = MediaCodec.BufferInfo()
        var stallCount = 0
        var frameCount = 0
        var lastLog = System.currentTimeMillis()
        while (running) {
            val cdc = codec ?: break
            val idx = cdc.dequeueOutputBuffer(info, 10_000L)
            if (idx < 0) {
                stallCount++
                if (stallCount > 300) {
                    Log.w(TAG, "encodeLoop stalled: ${stallCount} attempts, ${frameCount} frames")
                    stallCount = 0
                }
                continue
            }
            stallCount = 0
            frameCount++
            val now = System.currentTimeMillis()
            if (now - lastLog > 5000) {
                Log.i(TAG, "encodeLoop: ${frameCount} frames")
                lastLog = now
            }
            val data = ByteArray(info.size)
            val buf = cdc.getOutputBuffer(idx)!!
            buf.get(data)
            cdc.releaseOutputBuffer(idx, false)
            if (info.flags and MediaCodec.BUFFER_FLAG_CODEC_CONFIG != 0) {
                extractSpsAndPps(data); continue
            }
            val keyFrame = info.flags and MediaCodec.BUFFER_FLAG_KEY_FRAME != 0
            if (keyFrame) { spsNal?.let { pushPreviewNal(it); sendNal(it) }; ppsNal?.let { pushPreviewNal(it); sendNal(it) } }
            for (nal in splitAnnexB(data)) {
                pushPreviewNal(nal)
                sendNal(nal)
            }
        }
    }

    private fun sendNal(nal: ByteArray) {
        if (nal.isEmpty()) return
        sendNalNative(nal)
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
            if (data[i] == 0.toByte() && data[i+1] == 0.toByte() && data[i+2] == 1.toByte()) {
                if (start >= 0) out.add(data.sliceArray(start until i))
                start = i + 3; i = start
            } else if (i+3 < data.size && data[i]==0.toByte() && data[i+1]==0.toByte() && data[i+2]==0.toByte() && data[i+3]==1.toByte()) {
                if (start >= 0) out.add(data.sliceArray(start until i))
                start = i + 4; i = start
            } else i++
        }
        if (start >= 0 && start < data.size) out.add(data.sliceArray(start until data.size))
        return out.filter { it.isNotEmpty() }
    }

    fun stop() {
        running = false
        spsNal = null
        ppsNal = null
        try { wakeLock?.release() } catch (_: Exception) {}
        wakeLock = null
        // Capture references for background cleanup to avoid ANR
        val session = captureSession
        val camera = cameraDevice
        val cdc = codec
        val nodeStartedLocal = nodeStarted
        val thread = cameraThread
        captureSession = null
        cameraDevice = null
        codec = null
        nodeStarted = false
        cameraThread = null
        Thread {
            try { session?.stopRepeating() } catch (_: Exception) {}
            try { session?.close() } catch (_: Exception) {}
            try { camera?.close() } catch (_: Exception) {}
            try { cdc?.stop(); cdc?.release() } catch (_: Exception) {}
            if (nodeStartedLocal) { stopNode() }
            thread?.quitSafely()
            Log.i(TAG, "iroh sender stopped")
        }.start()
    }
}

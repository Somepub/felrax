package ee.felrax.android

import android.content.Context
import android.hardware.camera2.*
import android.media.MediaCodec
import android.media.MediaCodecInfo
import android.media.MediaFormat
import android.os.Handler
import android.os.HandlerThread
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

        mgr.openCamera(cameraId, object : CameraDevice.StateCallback() {
            override fun onOpened(camera: CameraDevice) {
                cameraDevice = camera
                camera.createCaptureSession(listOf(surface),
                    object : CameraCaptureSession.StateCallback() {
                        override fun onConfigured(s: CameraCaptureSession) {
                            captureSession = s
                            val req = camera.createCaptureRequest(CameraDevice.TEMPLATE_RECORD).apply {
                                addTarget(surface)
                                set(CaptureRequest.CONTROL_AE_TARGET_FPS_RANGE, android.util.Range(targetFps, targetFps))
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

    private fun encodeLoop() {
        val info = MediaCodec.BufferInfo()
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
            val keyFrame = info.flags and MediaCodec.BUFFER_FLAG_KEY_FRAME != 0
            if (keyFrame) { spsNal?.let { sendNal(it) }; ppsNal?.let { sendNal(it) } }
            for (nal in splitAnnexB(data)) sendNal(nal)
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
        running = false; spsNal = null; ppsNal = null
        try { captureSession?.stopRepeating() } catch (_: Exception) {}
        try { captureSession?.close() } catch (_: Exception) {}
        try { cameraDevice?.close() } catch (_: Exception) {}
        try { codec?.stop(); codec?.release() } catch (_: Exception) {}
        if (nodeStarted) { stopNode(); nodeStarted = false }
        cameraThread?.quitSafely(); cameraThread = null
        Log.i(TAG, "iroh sender stopped")
    }
}

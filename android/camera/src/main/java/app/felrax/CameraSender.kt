package app.felrax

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
import android.os.Bundle
import android.os.Handler
import android.os.HandlerThread
import android.os.Looper
import android.os.PowerManager
import android.util.Log
import java.net.DatagramPacket
import java.net.InetAddress
import java.net.MulticastSocket
import java.security.SecureRandom
import java.util.concurrent.Executor

object CameraSender {

    enum class Mode { RTP_UDP, IROH }

    private const val TAG = "felrax-cam"
    private const val ENCODE_TIMEOUT_US = 10_000L
    private const val LOG_INTERVAL_MS = 5_000L
    private const val RTP_CLOCK = 90_000L
    private const val MAX_PAYLOAD = 1200
    const val RTP_PORT = 5004
    private const val WAKE_LOCK_TIMEOUT_MS = 10L * 60 * 1000L
    private const val WAKE_LOCK_RENEW_INTERVAL_MS = 5L * 60 * 1000L
    private const val OFFER_RENEW_INTERVAL_MS = 15_000L
    private const val SRTP_OFFER_PREFIX = "SRTP1:"

    private var thread: HandlerThread? = null
    private var session: StreamingSession? = null
    private var encodeThread: Thread? = null
    @Volatile private var codec: MediaCodec? = null
    private var inputSurface: android.view.Surface? = null
    @Volatile var running = false
    private var wakeLock: PowerManager.WakeLock? = null
    private val wakeLockHandler = Handler(Looper.getMainLooper())
    private val offerHandler = Handler(Looper.getMainLooper())
    private val renewWakeLock = object : Runnable {
        override fun run() {
            if (!running) return
            wakeLock?.acquire(WAKE_LOCK_TIMEOUT_MS)
            wakeLockHandler.postDelayed(this, WAKE_LOCK_RENEW_INTERVAL_MS)
        }
    }
    private var cfg: CameraConfig? = null
    private var mode: Mode = Mode.IROH
    @Volatile private var captureGeneration = 0L
    @Volatile private var av1SequenceHeader: ByteArray? = null
    @Volatile private var spsNal: ByteArray? = null
    @Volatile private var ppsNal: ByteArray? = null

    private var socket: MulticastSocket? = null
    private var multicastLock: WifiManager.MulticastLock? = null
    private var seqNum = 0
    private var rtpTs = 0L
    private val ssrc = SecureRandom().nextInt()
    @Volatile private var rtpRoc = 0
    @Volatile private var activeRtpKeyMaterial: ByteArray? = null
    private var inetGroup: InetAddress? = null
    private var rtpPort = RTP_PORT
    @Volatile private var activeOfferUid: String? = null
    @Volatile private var activeOfferPayload: String? = null

    private val renewOffer = object : Runnable {
        override fun run() {
            if (!running) return
            val uid = activeOfferUid
            val offer = when (mode) {
                Mode.RTP_UDP -> buildRtpOffer()
                Mode.IROH -> currentNodeAddress()?.let {
                    android.util.Base64.encodeToString(it, android.util.Base64.NO_WRAP)
                } ?: activeOfferPayload
            }
            if (uid != null && offer != null && (mode == Mode.RTP_UDP || nodeStarted)) {
                if (mode == Mode.IROH && offer != activeOfferPayload) {
                    Log.i(TAG, "Iroh camera offer address refreshed")
                }
                activeOfferPayload = offer
                CameraCapture.sendCameraSignal(0, uid, "", offer)
                offerHandler.postDelayed(this, OFFER_RENEW_INTERVAL_MS)
            }
        }
    }

    @Volatile var nodeStarted = false

    @JvmStatic external fun startNode(): ByteArray?
    @JvmStatic external fun currentNodeAddress(): ByteArray?
    @JvmStatic external fun stopNode()
    @JvmStatic external fun sendNalNative(nal: ByteArray)
    @JvmStatic external fun configureRtpSrtp(key: ByteArray, salt: ByteArray, ssrc: Int): Boolean
    @JvmStatic external fun protectRtpPacket(packet: ByteArray): ByteArray?
    @JvmStatic external fun clearRtpSrtp()
    @JvmStatic external fun getTargetFps(): Int
    @JvmStatic external fun getTargetBitrate(): Int
    @JvmStatic external fun getTargetWidth(): Int
    @JvmStatic external fun getTargetHeight(): Int
    @JvmStatic external fun getIFrameInterval(): Int
    @JvmStatic external fun getVideoCodec(): Int
    @JvmStatic external fun isFrontCamera(): Boolean
    @JvmStatic external fun setMaxFps(maxFps: Int)
    @JvmStatic external fun pushPreviewNal(nal: ByteArray)
    @JvmStatic external fun storeDecoderClass(cls: Class<*>)

    @Synchronized
    fun start(
        context: Context,
        streamMode: Mode,
        uid: String = "",
        multicastGroup: String = "",
        port: Int = RTP_PORT,
    ) {
        if (running) return
        if (context.checkSelfPermission(android.Manifest.permission.CAMERA) != PackageManager.PERMISSION_GRANTED) {
            throw SecurityException("Camera permission is not granted")
        }
        mode = streamMode
        running = true
        val generation = ++captureGeneration
        try {
            cfg = CameraConfig.load()
            val cameraConfig = cfg ?: throw IllegalStateException("Camera configuration is unavailable")
            Log.i(TAG, "Starting $mode: ${cameraConfig.width}x${cameraConfig.height} @${cameraConfig.fps}fps ${cameraConfig.bitrate / 1000}kbps")

            acquireWakeLock(context)
            setupEncoder(cameraConfig)

            if (mode == Mode.RTP_UDP) {
                seqNum = 0
                rtpRoc = 0
                rtpTs = SecureRandom().nextInt().toLong() and 0xffffffffL
                inetGroup = InetAddress.getByName(multicastGroup)
                rtpPort = port.coerceIn(1024, 65_535)
                setupMulticast(context)
                if (!announceRtp(uid)) {
                    throw IllegalStateException("RTP encryption startup failed")
                }
            } else if (!announce(uid)) {
                throw IllegalStateException("Iroh endpoint startup failed")
            }
            setupCamera(context, cameraConfig, generation)
        } catch (error: Throwable) {
            Log.e(TAG, "Camera startup failed", error)
            stop()
            throw error
        }
    }

    @Synchronized
    fun stop() {
        captureGeneration++
        running = false
        spsNal = null; ppsNal = null; av1SequenceHeader = null
        wakeLockHandler.removeCallbacks(renewWakeLock)
        offerHandler.removeCallbacks(renewOffer)
        activeOfferUid = null
        activeOfferPayload = null
        activeRtpKeyMaterial?.fill(0)
        activeRtpKeyMaterial = null
        safely { wakeLock?.release() }; wakeLock = null
        val s = session; val t = thread; val c = codec; val surface = inputSurface; val encoder = encodeThread
        session = null; thread = null
        codec = null; inputSurface = null; encodeThread = null

        s?.let { safely { it.captureSession.stopRepeating() } }
        s?.let { safely { it.captureSession.close() } }
        s?.let { safely { it.camera.close() } }
        s?.let { safely { it.codec.stop(); it.codec.release() } }
        if (s == null) c?.let { safely { it.stop(); it.release() } }
        surface?.let { safely { it.release() } }

        if (mode == Mode.RTP_UDP) {
            safely { socket?.close() }; socket = null
            multicastLock?.release(); multicastLock = null
            clearRtpSrtp()
        } else {
            if (nodeStarted) stopNode()
            nodeStarted = false
        }

        t?.quitSafely()
        if (encoder != null && encoder !== Thread.currentThread()) {
            safely { encoder.join(500) }
        }
        cfg = null
        inetGroup = null
        Log.i(TAG, "Camera sender ($mode) stopped")
    }

    private fun announce(uid: String): Boolean {
        val addrBytes = startNode() ?: run {
            Log.e(TAG, "node start failed")
            return false
        }
        nodeStarted = true
        Log.i(TAG, "iroh node started, addr=${addrBytes.size} bytes")
        val encoded = android.util.Base64.encodeToString(addrBytes, android.util.Base64.NO_WRAP)
        publishOffer(uid, encoded)
        return true
    }

    private fun announceRtp(uid: String): Boolean {
        val key = ByteArray(16)
        val salt = ByteArray(12)
        SecureRandom().nextBytes(key)
        SecureRandom().nextBytes(salt)
        if (!configureRtpSrtp(key, salt, ssrc)) {
            key.fill(0)
            salt.fill(0)
            Log.e(TAG, "SRTP sender initialization failed")
            return false
        }
        val material = key + salt
        key.fill(0)
        salt.fill(0)
        activeRtpKeyMaterial?.fill(0)
        activeRtpKeyMaterial = material
        publishOffer(uid, buildRtpOffer() ?: return false)
        return true
    }

    private fun buildRtpOffer(): String? {
        val keyMaterial = activeRtpKeyMaterial ?: return null
        val offerMaterial = keyMaterial + byteArrayOf(
            (ssrc ushr 24).toByte(),
            (ssrc ushr 16).toByte(),
            (ssrc ushr 8).toByte(),
            ssrc.toByte(),
            (rtpRoc ushr 24).toByte(),
            (rtpRoc ushr 16).toByte(),
            (rtpRoc ushr 8).toByte(),
            rtpRoc.toByte(),
        )
        val encoded = android.util.Base64.encodeToString(offerMaterial, android.util.Base64.NO_WRAP)
        offerMaterial.fill(0)
        return SRTP_OFFER_PREFIX + encoded
    }

    private fun publishOffer(uid: String, payload: String) {
        activeOfferUid = uid
        activeOfferPayload = payload
        CameraCapture.sendCameraSignal(0, uid, "", payload)
        offerHandler.removeCallbacks(renewOffer)
        offerHandler.postDelayed(renewOffer, OFFER_RENEW_INTERVAL_MS)
    }

    private fun setupMulticast(context: Context) {
        val wm = context.applicationContext.getSystemService(Context.WIFI_SERVICE) as WifiManager
        safely {
            multicastLock = wm.createMulticastLock("felrax-rtp-send").also {
                it.setReferenceCounted(false)
                it.acquire()
            }
        }
        socket = MulticastSocket().also {
            it.timeToLive = 4
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                it.setOption(java.net.StandardSocketOptions.IP_MULTICAST_LOOP, true)
            }
        }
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
        val mime = AndroidVideoCodecs.mime(cfg.codec)
        val fmt = MediaFormat.createVideoFormat(mime, cfg.width, cfg.height).apply {
            setInteger(MediaFormat.KEY_COLOR_FORMAT, MediaCodecInfo.CodecCapabilities.COLOR_FormatSurface)
            setInteger(MediaFormat.KEY_BIT_RATE, cfg.bitrate)
            setInteger(MediaFormat.KEY_FRAME_RATE, cfg.fps)
            setInteger(MediaFormat.KEY_I_FRAME_INTERVAL, cfg.iFrameInterval)
        }
        val candidates = AndroidVideoCodecs.encoders(cfg.codec)
        var lastError: Throwable? = null
        for (info in candidates) {
            val c = try {
                MediaCodec.createByCodecName(info.name)
            } catch (error: Throwable) {
                lastError = error
                continue
            }
            try {
                c.configure(fmt, null, null, MediaCodec.CONFIGURE_FLAG_ENCODE)
                val surface = c.createInputSurface()
                c.start()
                codec = c
                inputSurface = surface
                val acceleration = if (AndroidVideoCodecs.isHardwareCodec(info)) {
                    "hardware"
                } else {
                    "software"
                }
                Log.i(TAG, "Using $acceleration ${cfg.codec} encoder ${info.name}")
                encodeThread = Thread(::encodeLoop, "cam-encode").also { it.start() }
                return
            } catch (error: Throwable) {
                lastError = error
                safely { c.stop() }
                safely { c.release() }
            }
        }
        val details = lastError?.message?.let { ": $it" }.orEmpty()
        throw IllegalStateException(
            if (candidates.isEmpty()) {
                "No ${cfg.codec} encoder is available on this device."
            } else {
                "No ${cfg.codec} encoder could be configured$details"
            },
            lastError,
        )
    }

    private fun setupCamera(context: Context, cfg: CameraConfig, generation: Long) {
        val t = HandlerThread("cam-capture").also { it.start() }
        thread = t; val handler = Handler(t.looper)
        val surface = inputSurface!!
        val cdc = codec!!
        val facing = if (cfg.frontCamera) CameraCharacteristics.LENS_FACING_FRONT
                     else CameraCharacteristics.LENS_FACING_BACK
        val mgr = context.getSystemService(Context.CAMERA_SERVICE) as CameraManager
        val camId = mgr.cameraIdList.firstOrNull { id ->
            mgr.getCameraCharacteristics(id).get(CameraCharacteristics.LENS_FACING) == facing
        } ?: mgr.cameraIdList.firstOrNull()
            ?: throw IllegalStateException("No camera device is available")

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
            CameraCapture.stop()
            return
        }

        mgr.openCamera(camId, object : CameraDevice.StateCallback() {
                override fun onOpened(camera: CameraDevice) {
                    if (!isCurrentCapture(generation)) {
                        camera.close()
                        return
                    }
                    val stateCallback = object : CameraCaptureSession.StateCallback() {
                        override fun onConfigured(s: CameraCaptureSession) {
                            synchronized(this@CameraSender) {
                                if (!isCurrentCapture(generation)) {
                                    s.close()
                                    camera.close()
                                    return
                                }
                                session = StreamingSession(camera, s, cdc)
                                val req = camera.createCaptureRequest(CameraDevice.TEMPLATE_RECORD).apply {
                                    addTarget(surface)
                                    set(CaptureRequest.CONTROL_AE_TARGET_FPS_RANGE, bestRange)
                                }.build()
                                s.setRepeatingRequest(req, null, handler)
                                Log.i(TAG, "$mode stream started")
                            }
                        }

                        override fun onConfigureFailed(s: CameraCaptureSession) {
                            Log.e(TAG, "configure failed")
                            CameraCapture.stop()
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
                override fun onDisconnected(c: CameraDevice) { c.close(); CameraCapture.stop() }
                override fun onError(c: CameraDevice, e: Int) { c.close(); CameraCapture.stop() }
            }, handler)
    }

    private fun isCurrentCapture(generation: Long): Boolean =
        running && captureGeneration == generation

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
                when (idx) {
                    MediaCodec.INFO_TRY_AGAIN_LATER -> {
                        if (mode == Mode.IROH && ++stallCount > 300) {
                            Log.w(TAG, "encode stalled: $stallCount attempts, $frameCount frames")
                            stallCount = 0
                        }
                        continue
                    }
                    MediaCodec.INFO_OUTPUT_FORMAT_CHANGED -> {
                        updateCodecConfig(cdc.outputFormat)
                        continue
                    }
                    MediaCodec.INFO_OUTPUT_BUFFERS_CHANGED -> continue
                    else -> if (idx < 0) continue
                }
                stallCount = 0; frameCount++
                val now = System.currentTimeMillis()
                if (now - lastLog > LOG_INTERVAL_MS) {
                    Log.i(TAG, "encodeLoop: $frameCount frames")
                    lastLog = now
                }
                val data = try {
                    if (info.size <= 0) continue
                    val output = cdc.getOutputBuffer(idx) ?: continue
                    val view = output.duplicate()
                    val start = info.offset.coerceAtLeast(0)
                    val end = (info.offset + info.size).coerceAtMost(view.capacity())
                    if (start >= end) continue
                    view.position(start)
                    view.limit(end)
                    ByteArray(end - start).also { view.get(it) }
                } finally {
                    cdc.releaseOutputBuffer(idx, false)
                }

                if (info.flags and MediaCodec.BUFFER_FLAG_CODEC_CONFIG != 0) {
                    if (cfg?.codec == VideoCodec.AV1) {
                        Av1Utils.sequenceHeader(data)?.let { sequenceHeader ->
                            av1SequenceHeader = sequenceHeader
                            val configUnit = Av1Utils.sequenceHeaderUnit(sequenceHeader)
                            pushPreviewNal(configUnit)
                            sendEncodedUnit(configUnit)
                        }
                    } else if (cfg?.codec == VideoCodec.H264) {
                        H264Utils.extractSpsPps(data, onSps = { spsNal = it }, onPps = { ppsNal = it })
                    }
                    continue
                }
                val keyFrame = info.flags and MediaCodec.BUFFER_FLAG_KEY_FRAME != 0
                if (cfg?.codec == VideoCodec.AV1) {
                    val unit = Av1Utils.temporalUnit(data, av1SequenceHeader.takeIf { keyFrame })
                    pushPreviewNal(unit)
                    sendEncodedUnit(unit)
                } else if (cfg?.codec == VideoCodec.VP8) {
                    pushPreviewNal(data)
                    sendEncodedUnit(data)
                } else {
                    if (keyFrame) {
                        spsNal?.let { pushPreviewNal(it); sendEncodedUnit(it) }
                        ppsNal?.let { pushPreviewNal(it); sendEncodedUnit(it) }
                    }
                    H264Utils.splitNals(data).forEach { nal ->
                        pushPreviewNal(nal)
                        sendEncodedUnit(nal)
                    }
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

    private fun updateCodecConfig(format: MediaFormat) {
        if (cfg?.codec == VideoCodec.H264) {
            format.getByteBuffer("csd-0")?.duplicate()?.let { buffer ->
                val data = ByteArray(buffer.remaining()).also { buffer.get(it) }
                H264Utils.extractSpsPps(data, onSps = { spsNal = it }, onPps = { ppsNal = it })
                if (spsNal == null && data.isNotEmpty() && (data[0].toInt() and 0x1f) == 7) spsNal = data
            }
            format.getByteBuffer("csd-1")?.duplicate()?.let { buffer ->
                val data = ByteArray(buffer.remaining()).also { buffer.get(it) }
                H264Utils.extractSpsPps(data, onSps = { spsNal = it }, onPps = { ppsNal = it })
                if (ppsNal == null && data.isNotEmpty() && (data[0].toInt() and 0x1f) == 8) ppsNal = data
            }
            return
        }
        if (cfg?.codec != VideoCodec.AV1) return
        val sequenceHeader = format.getByteBuffer("csd-0")?.duplicate()?.let { buffer ->
            ByteArray(buffer.remaining()).also { buffer.get(it) }
        }?.let(Av1Utils::sequenceHeader)
        if (sequenceHeader != null) av1SequenceHeader = sequenceHeader
    }

    @JvmStatic
    fun requestKeyFrame() {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.M) return
        runCatching {
            codec?.setParameters(Bundle().apply {
                putInt(MediaCodec.PARAMETER_KEY_REQUEST_SYNC_FRAME, 0)
            })
        }.onFailure { error -> Log.w(TAG, "Unable to request key frame", error) }
    }

    private fun sendEncodedUnit(unit: ByteArray) {
        if (unit.isEmpty()) return
        if (mode == Mode.IROH) {
            sendNalNative(unit)
        } else {
            when (cfg?.codec) {
                VideoCodec.AV1 -> sendAv1Unit(unit)
                VideoCodec.VP8 -> sendVp8Frame(unit)
                VideoCodec.H264, null -> sendH264Nal(unit)
            }
        }
    }

    private fun sendVp8Frame(frame: ByteArray) {
        if (frame.isEmpty()) return
        val sock = socket ?: return
        val group = inetGroup ?: return
        var offset = 0
        var first = true
        while (offset < frame.size) {
            val chunkLength = minOf(MAX_PAYLOAD - 1, frame.size - offset)
            val last = offset + chunkLength == frame.size
            val packet = ByteArray(13 + chunkLength)
            writeRtpHdr(packet, last)
            packet[12] = if (first) 0x10 else 0x00
            frame.copyInto(packet, 13, offset, offset + chunkLength)
            sendProtectedRtpPacket(sock, packet, group)
            offset += chunkLength
            first = false
        }
    }

    private fun sendH264Nal(nal: ByteArray) {
        if (nal.isEmpty()) return
        val sock = socket ?: return
        val group = inetGroup ?: return
        if (nal.size <= MAX_PAYLOAD) {
            val packet = ByteArray(12 + nal.size)
            writeRtpHdr(packet, false)
            nal.copyInto(packet, 12)
            sendProtectedRtpPacket(sock, packet, group)
            return
        }
        val indicator = ((nal[0].toInt() and 0xE0) or 28).toByte()
        val type = nal[0].toInt() and 0x1F
        var offset = 1
        var first = true
        while (offset < nal.size) {
            val chunkLength = minOf(MAX_PAYLOAD - 2, nal.size - offset)
            val last = offset + chunkLength == nal.size
            val header = ((if (first) 0x80 else 0) or (if (last) 0x40 else 0) or type).toByte()
            val packet = ByteArray(14 + chunkLength)
            writeRtpHdr(packet, last)
            packet[12] = indicator
            packet[13] = header
            nal.copyInto(packet, 14, offset, offset + chunkLength)
            sendProtectedRtpPacket(sock, packet, group)
            offset += chunkLength
            first = false
        }
    }

    private fun sendAv1Unit(unit: ByteArray) {
        val sock = socket ?: return
        val group = inetGroup ?: return
        var offset = 0
        var first = true
        while (offset < unit.size) {
            val chunkLength = minOf(MAX_PAYLOAD - 2, unit.size - offset)
            val last = offset + chunkLength == unit.size
            val packet = ByteArray(12 + 2 + chunkLength)
            writeRtpHdr(packet, last)
            packet[12] = 0xA1.toByte()
            packet[13] = ((if (first) 0x80 else 0) or (if (last) 0x40 else 0)).toByte()
            unit.copyInto(packet, 14, offset, offset + chunkLength)
            sendProtectedRtpPacket(sock, packet, group)
            offset += chunkLength
            first = false
        }
    }

    private fun sendProtectedRtpPacket(sock: MulticastSocket, packet: ByteArray, group: InetAddress) {
        val protected = protectRtpPacket(packet)
        if (seqNum == 0xffff) {
            rtpRoc++
            offerHandler.post {
                val uid = activeOfferUid
                val offer = if (running && mode == Mode.RTP_UDP) buildRtpOffer() else null
                if (uid != null && offer != null) {
                    activeOfferPayload = offer
                    CameraCapture.sendCameraSignal(0, uid, "", offer)
                }
            }
        }
        seqNum = (seqNum + 1) and 0xffff
        if (protected == null) {
            Log.w(TAG, "SRTP packet protection failed")
            return
        }
        runCatching { sock.send(DatagramPacket(protected, protected.size, group, rtpPort)) }
            .onFailure { error -> Log.w(TAG, "RTP multicast send failed", error) }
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

    private inline fun safely(action: () -> Unit) {
        try {
            action()
        } catch (error: InterruptedException) {
            Thread.currentThread().interrupt()
            Log.w(TAG, "Camera cleanup interrupted", error)
        } catch (error: Exception) {
            Log.w(TAG, "Camera cleanup failed", error)
        }
    }
}

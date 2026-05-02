package ee.felrax.android

import android.content.Context
import android.util.Log
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody.Companion.toRequestBody
import org.webrtc.*
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

/**
 * Publishes camera to MediaMTX via WebRTC WHIP protocol.
 *
 * Flow: Camera2 → WebRTC VideoTrack → H.264 (hardware encoder) → DTLS-SRTP
 *       → MediaMTX WHIP endpoint (http://host:8889/streamName/whip)
 *
 * Viewers watch at:  http://host:8889/streamName          (browser, WebRTC)
 *                    rtsp://host:8554/streamName           (VLC, ffplay, etc.)
 *                    http://host:8888/streamName/index.m3u8 (HLS)
 */
object CameraWebRtcSender {
    private const val TAG = "felrax-webrtc"

    private var factory: PeerConnectionFactory? = null
    private var pc: PeerConnection? = null
    private var capturer: Camera2Capturer? = null
    private var surfaceHelper: SurfaceTextureHelper? = null

    @Volatile private var running = false

    private val http = OkHttpClient.Builder()
        .connectTimeout(10, TimeUnit.SECONDS)
        .readTimeout(10, TimeUnit.SECONDS)
        .build()

    fun start(context: Context, host: String, port: Int, streamName: String) {
        if (running) return
        running = true

        Thread {
            try {
                doStart(context, host, port, streamName)
            } catch (t: Throwable) {
                Log.e(TAG, "start failed", t)
                running = false
            }
        }.also { it.name = "webrtc-start" }.start()
    }

    private fun doStart(context: Context, host: String, port: Int, streamName: String) {
        // -- 1. Initialise WebRTC --
        PeerConnectionFactory.initialize(
            PeerConnectionFactory.InitializationOptions.builder(context)
                .setEnableInternalTracer(false)
                .createInitializationOptions()
        )

        val encoderFactory = DefaultVideoEncoderFactory(
            EglBase.create().eglBaseContext,
            /* enableIntelVp8Encoder */ true,
            /* enableH264HighProfile */ true
        )
        val decoderFactory = DefaultVideoDecoderFactory(EglBase.create().eglBaseContext)

        factory = PeerConnectionFactory.builder()
            .setVideoEncoderFactory(encoderFactory)
            .setVideoDecoderFactory(decoderFactory)
            .createPeerConnectionFactory()

        // -- 2. Camera capturer (back camera) --
        val enumerator = Camera2Enumerator(context)
        val cameraId = enumerator.deviceNames.firstOrNull { enumerator.isBackFacing(it) }
            ?: enumerator.deviceNames.firstOrNull()
            ?: run { Log.e(TAG, "No camera found"); running = false; return }

        surfaceHelper = SurfaceTextureHelper.create("CaptureThread", EglBase.create().eglBaseContext)
        capturer = Camera2Capturer(context, cameraId, null)

        val videoSource = factory!!.createVideoSource(/* isScreencast */ false)
        capturer!!.initialize(surfaceHelper, context, videoSource.capturerObserver)
        capturer!!.startCapture(640, 480, 15)

        val videoTrack = factory!!.createVideoTrack("v0", videoSource)

        // -- 3. PeerConnection with a public STUN server --
        val iceServers = listOf(
            PeerConnection.IceServer.builder("stun:stun.l.google.com:19302").createIceServer()
        )
        val config = PeerConnection.RTCConfiguration(iceServers).apply {
            sdpSemantics = PeerConnection.SdpSemantics.UNIFIED_PLAN
            bundlePolicy = PeerConnection.BundlePolicy.MAXBUNDLE
            rtcpMuxPolicy = PeerConnection.RtcpMuxPolicy.REQUIRE
            continualGatheringPolicy = PeerConnection.ContinualGatheringPolicy.GATHER_ONCE
        }

        // Latch to wait until ICE gathering is complete before sending the offer
        val iceDone = CountDownLatch(1)

        val observer = object : PeerConnection.Observer {
            override fun onIceGatheringChange(s: PeerConnection.IceGatheringState) {
                if (s == PeerConnection.IceGatheringState.COMPLETE) iceDone.countDown()
            }
            override fun onSignalingChange(s: PeerConnection.SignalingState) {}
            override fun onIceConnectionChange(s: PeerConnection.IceConnectionState) {
                Log.i(TAG, "ICE state: $s")
            }
            override fun onIceConnectionReceivingChange(b: Boolean) {}
            override fun onIceCandidatesRemoved(c: Array<out IceCandidate>) {}
            override fun onIceCandidate(c: IceCandidate) {}
            override fun onAddStream(s: MediaStream) {}
            override fun onRemoveStream(s: MediaStream) {}
            override fun onDataChannel(d: DataChannel) {}
            override fun onRenegotiationNeeded() {}
            override fun onAddTrack(r: RtpReceiver, s: Array<out MediaStream>) {}
        }

        pc = factory!!.createPeerConnection(config, observer)
            ?: run { Log.e(TAG, "createPeerConnection failed"); running = false; return }

        pc!!.addTrack(videoTrack, listOf("stream0"))

        // -- 4. Create SDP offer --
        val offerLatch = CountDownLatch(1)
        var offerSdp: SessionDescription? = null

        pc!!.createOffer(object : SdpObserver {
            override fun onCreateSuccess(sdp: SessionDescription) {
                offerSdp = sdp
                pc!!.setLocalDescription(object : SdpObserver {
                    override fun onSetSuccess() { offerLatch.countDown() }
                    override fun onSetFailure(e: String) { Log.e(TAG, "setLocal: $e"); offerLatch.countDown() }
                    override fun onCreateSuccess(s: SessionDescription) {}
                    override fun onCreateFailure(e: String) {}
                }, sdp)
            }
            override fun onCreateFailure(e: String) { Log.e(TAG, "createOffer: $e"); offerLatch.countDown() }
            override fun onSetSuccess() {}
            override fun onSetFailure(e: String) {}
        }, MediaConstraints())

        offerLatch.await(5, TimeUnit.SECONDS)

        // Wait for ICE gathering (max 3 s) so the offer includes all candidates
        iceDone.await(3, TimeUnit.SECONDS)

        val sdpWithCandidates = pc!!.localDescription
            ?: run { Log.e(TAG, "no local SDP"); running = false; return }

        // -- 5. WHIP POST → get SDP answer --
        val whipUrl = "http://$host:$port/$streamName/whip"
        Log.i(TAG, "WHIP POST → $whipUrl")

        val body = sdpWithCandidates.description
            .toRequestBody("application/sdp".toMediaType())

        val resp = http.newCall(
            Request.Builder().url(whipUrl).post(body)
                .header("Content-Type", "application/sdp")
                .build()
        ).execute()

        if (!resp.isSuccessful) {
            Log.e(TAG, "WHIP failed: ${resp.code} ${resp.message}")
            running = false
            return
        }

        val answerSdp = resp.body?.string()
            ?: run { Log.e(TAG, "empty WHIP response"); running = false; return }

        // -- 6. Set remote description --
        val answer = SessionDescription(SessionDescription.Type.ANSWER, answerSdp)
        val answerLatch = CountDownLatch(1)
        pc!!.setRemoteDescription(object : SdpObserver {
            override fun onSetSuccess() { answerLatch.countDown() }
            override fun onSetFailure(e: String) { Log.e(TAG, "setRemote: $e"); answerLatch.countDown() }
            override fun onCreateSuccess(s: SessionDescription) {}
            override fun onCreateFailure(e: String) {}
        }, answer)
        answerLatch.await(5, TimeUnit.SECONDS)

        Log.i(TAG, "WebRTC stream live at http://$host:$port/$streamName")
    }

    fun stop() {
        running = false
        try { capturer?.stopCapture() } catch (_: Throwable) {}
        capturer?.dispose()
        surfaceHelper?.dispose()
        pc?.close()
        factory?.dispose()
        capturer = null
        surfaceHelper = null
        pc = null
        factory = null
        Log.i(TAG, "WebRTC sender stopped")
    }
}

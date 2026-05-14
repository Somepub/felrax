package ee.felrax.android

import android.content.Context
import android.util.Log
import org.webrtc.*
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

/**
 * Streams camera via WebRTC using the Felrax gRPC plugin bus for signaling.
 *
 * Signaling flow:
 *   1. Create PeerConnection + SDP offer
 *   2. Send offer via CameraCapture.sendWebRtcSignal() → Rust HOST_BUS → gRPC → all peers
 *   3. Peers receive offer, create answer, send back via gRPC bus
 *   4. We receive answer via deliverSignal() called from Rust
 *   5. ICE candidates exchanged the same way
 *   6. P2P WebRTC connection established
 *
 * For LAN: host ICE candidates are sufficient, no STUN needed.
 * For internet: stun.l.google.com:19302 is used (free, no setup).
 */
object CameraWebRtcSender {
    private const val TAG = "felrax-webrtc"

    private var eglBase: EglBase? = null
    private var factory: PeerConnectionFactory? = null
    private var pc: PeerConnection? = null
    private var capturer: Camera2Capturer? = null
    private var surfaceHelper: SurfaceTextureHelper? = null

    @Volatile private var running = false
    @Volatile private var streamUid: String = ""

    // ── signal delivery from Rust ────────────────────────────────────────────

    private val answerLatch = CountDownLatch(1)
    @Volatile private var pendingAnswer: String? = null

    /**
     * Called by Rust (via JNI) when a WebRtcSignal arrives that targets this sender.
     * signal_type: 0=OFFER  1=ANSWER  2=ICE_CANDIDATE  3=LEAVE
     */
    @JvmStatic
    fun deliverSignal(signalType: Int, fromUid: String, payload: String) {
        when (signalType) {
            1 -> { // ANSWER
                Log.i(TAG, "received SDP answer from $fromUid")
                pendingAnswer = payload
                answerLatch.countDown()
            }
            2 -> { // ICE_CANDIDATE
                Log.d(TAG, "received ICE from $fromUid")
                pc?.let { conn ->
                    try {
                        val parts = payload.split("\n", limit = 3)
                        if (parts.size == 3) {
                            conn.addIceCandidate(IceCandidate(parts[0], parts[1].toInt(), parts[2]))
                        }
                    } catch (t: Throwable) {
                        Log.w(TAG, "addIceCandidate failed: $t")
                    }
                }
            }
            3 -> stop() // LEAVE
        }
    }

    // ── start / stop ─────────────────────────────────────────────────────────

    fun start(context: Context, host: String, port: Int, uid: String) {
        if (running) stop()
        running = true
        streamUid = uid

        Thread {
            try {
                doStart(context, uid)
            } catch (t: Throwable) {
                Log.e(TAG, "WebRTC start failed", t)
                running = false
            }
        }.also { it.name = "webrtc-start" }.start()
    }

    private fun doStart(context: Context, uid: String) {
        // ── 1. Initialise factory ────────────────────────────────────────────
        PeerConnectionFactory.initialize(
            PeerConnectionFactory.InitializationOptions.builder(context)
                .setEnableInternalTracer(false)
                .setFieldTrials(
                    "WebRTC-DisableRtpExtensionEncryption/Enabled/" +
                    "WebRTC-KeepAbsSendTimeExtension/Enabled/"
                )
                .createInitializationOptions()
        )

        val shared = EglBase.create().also { eglBase = it }
        val encoderFactory = DefaultVideoEncoderFactory(
            shared.eglBaseContext, true, true
        )
        val decoderFactory = DefaultVideoDecoderFactory(shared.eglBaseContext)

        factory = PeerConnectionFactory.builder()
            .setVideoEncoderFactory(encoderFactory)
            .setVideoDecoderFactory(decoderFactory)
            .setOptions(PeerConnectionFactory.Options().also {
                it.disableNetworkMonitor = false
            })
            .createPeerConnectionFactory()

        // ── 2. Camera ────────────────────────────────────────────────────────
        val enumerator = Camera2Enumerator(context)
        val cameraId = enumerator.deviceNames
            .firstOrNull { enumerator.isBackFacing(it) }
            ?: enumerator.deviceNames.firstOrNull()
            ?: run { Log.e(TAG, "no camera"); running = false; return }

        surfaceHelper = SurfaceTextureHelper.create("CaptureThread", shared.eglBaseContext)
        capturer = Camera2Capturer(context, cameraId, null)

        val videoSource = factory!!.createVideoSource(false)
        capturer!!.initialize(surfaceHelper, context, videoSource.capturerObserver)
        capturer!!.startCapture(640, 480, 15)

        val videoTrack = factory!!.createVideoTrack("v0", videoSource)

        // ── 3. PeerConnection ────────────────────────────────────────────────
        val iceServers = listOf(
            // Works for LAN without STUN; also helps with internet NAT traversal.
            PeerConnection.IceServer.builder("stun:stun.l.google.com:19302")
                .createIceServer()
        )
        val config = PeerConnection.RTCConfiguration(iceServers).apply {
            sdpSemantics    = PeerConnection.SdpSemantics.UNIFIED_PLAN
            bundlePolicy    = PeerConnection.BundlePolicy.MAXBUNDLE
            rtcpMuxPolicy   = PeerConnection.RtcpMuxPolicy.REQUIRE
            continualGatheringPolicy = PeerConnection.ContinualGatheringPolicy.GATHER_CONTINUALLY
        }

        val iceDone = CountDownLatch(1)

        val observer = object : PeerConnection.Observer {
            override fun onIceGatheringChange(s: PeerConnection.IceGatheringState) {
                Log.d(TAG, "ICE gathering: $s")
                if (s == PeerConnection.IceGatheringState.COMPLETE) iceDone.countDown()
            }
            override fun onIceCandidate(c: IceCandidate) {
                // Send each candidate via gRPC bus so the remote side can add it.
                val payload = "${c.sdpMid}\n${c.sdpMLineIndex}\n${c.sdp}"
                CameraCapture.sendWebRtcSignal(2 /* ICE */, uid, "", payload)
            }
            override fun onSignalingChange(s: PeerConnection.SignalingState) {}
            override fun onIceConnectionChange(s: PeerConnection.IceConnectionState) {
                Log.i(TAG, "ICE connection: $s")
            }
            override fun onIceConnectionReceivingChange(b: Boolean) {}
            override fun onIceCandidatesRemoved(c: Array<out IceCandidate>) {}
            override fun onAddStream(s: MediaStream) {}
            override fun onRemoveStream(s: MediaStream) {}
            override fun onDataChannel(d: DataChannel) {}
            override fun onRenegotiationNeeded() {}
            override fun onAddTrack(r: RtpReceiver, s: Array<out MediaStream>) {}
        }

        pc = factory!!.createPeerConnection(config, observer)
            ?: run { Log.e(TAG, "createPeerConnection failed"); running = false; return }

        pc!!.addTrack(videoTrack, listOf("stream0"))

        // ── 4. Create offer ──────────────────────────────────────────────────
        val offerLatch = CountDownLatch(1)
        var offerSdp: SessionDescription? = null

        pc!!.createOffer(object : SdpObserver {
            override fun onCreateSuccess(sdp: SessionDescription) {
                offerSdp = sdp
                pc!!.setLocalDescription(object : SdpObserver {
                    override fun onSetSuccess() { offerLatch.countDown() }
                    override fun onSetFailure(e: String) {
                        Log.e(TAG, "setLocal: $e"); offerLatch.countDown()
                    }
                    override fun onCreateSuccess(s: SessionDescription) {}
                    override fun onCreateFailure(e: String) {}
                }, sdp)
            }
            override fun onCreateFailure(e: String) {
                Log.e(TAG, "createOffer: $e"); offerLatch.countDown()
            }
            override fun onSetSuccess() {}
            override fun onSetFailure(e: String) {}
        }, MediaConstraints())

        offerLatch.await(10, TimeUnit.SECONDS)

        // Wait for at least host ICE candidates (max 3 s).
        iceDone.await(3, TimeUnit.SECONDS)

        val localSdp = pc!!.localDescription
            ?: run { Log.e(TAG, "no local SDP"); running = false; return }

        // ── 5. Broadcast offer via gRPC bus ──────────────────────────────────
        Log.i(TAG, "sending WebRTC offer via gRPC bus (stream: $uid)")
        CameraCapture.sendWebRtcSignal(0 /* OFFER */, uid, "" /* broadcast */, localSdp.description)

        // ── 6. Wait for SDP answer ───────────────────────────────────────────
        val gotAnswer = answerLatch.await(30, TimeUnit.SECONDS)
        if (!gotAnswer || pendingAnswer == null) {
            Log.e(TAG, "timed out waiting for WebRTC answer")
            running = false
            return
        }

        val answer = SessionDescription(SessionDescription.Type.ANSWER, pendingAnswer)
        val answerAppliedLatch = CountDownLatch(1)
        pc!!.setRemoteDescription(object : SdpObserver {
            override fun onSetSuccess() { answerAppliedLatch.countDown() }
            override fun onSetFailure(e: String) {
                Log.e(TAG, "setRemote: $e"); answerAppliedLatch.countDown()
            }
            override fun onCreateSuccess(s: SessionDescription) {}
            override fun onCreateFailure(e: String) {}
        }, answer)
        answerAppliedLatch.await(10, TimeUnit.SECONDS)

        Log.i(TAG, "WebRTC stream live — uid=$uid")
    }

    fun stop() {
        if (!running) return
        running = false
        // Notify peers we are leaving.
        if (streamUid.isNotEmpty()) {
            CameraCapture.sendWebRtcSignal(3 /* LEAVE */, streamUid, "", "")
        }
        try { capturer?.stopCapture() } catch (_: Throwable) {}
        capturer?.dispose()
        surfaceHelper?.dispose()
        pc?.close()
        factory?.dispose()
        eglBase?.release()
        capturer      = null
        surfaceHelper = null
        pc            = null
        factory       = null
        eglBase       = null
        streamUid     = ""
        Log.i(TAG, "WebRTC sender stopped")
    }
}

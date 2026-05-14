package ee.felrax.android

import android.content.Context
import android.util.Log
import org.webrtc.*

/**
 * In-app WebRTC receiver — plays a remote camera stream.
 *
 * When another device sends a WebRTC OFFER via the gRPC plugin bus,
 * Rust delivers it here via CameraCapture.sendWebRtcSignal JNI.
 * This class creates a PeerConnection as a receiver, generates an
 * SDP answer, sends it back, and confirms the ICE connection.
 *
 * Video rendering (VideoSink → RGBA → egui) will be added once
 * the signaling + ICE handshake is verified end-to-end.
 */
object CameraWebRtcReceiver {
    private const val TAG = "felrax-webrtc-recv"

    private var eglBase: EglBase? = null
    private var factory: PeerConnectionFactory? = null
    private var pc: PeerConnection? = null
    private var remoteUid: String = ""

    @Volatile var running = false

    // ── called from Rust JNI (CameraCapture.sendWebRtcSignal → gRPC → here) ───

    @JvmStatic
    fun deliverSignal(signalType: Int, fromUid: String, payload: String) {
        when (signalType) {
            0 -> { // OFFER
                Log.i(TAG, "offer from $fromUid — starting receiver")
                if (running) stop()
                remoteUid = fromUid
                startAsReceiver(payload)
            }
            2 -> { // ICE_CANDIDATE
                parseIce(payload)?.let { pc?.addIceCandidate(it) }
            }
            3 -> stop() // LEAVE
        }
    }

    // ── WebRTC setup ──────────────────────────────────────────────────────────

    private fun startAsReceiver(offerSdp: String) {
        val ctx = appContext()

        PeerConnectionFactory.initialize(
            PeerConnectionFactory.InitializationOptions.builder(ctx)
                .createInitializationOptions()
        )

        val shared = EglBase.create().also { eglBase = it }

        factory = PeerConnectionFactory.builder()
            .setVideoEncoderFactory(
                DefaultVideoEncoderFactory(shared.eglBaseContext, true, true))
            .setVideoDecoderFactory(
                DefaultVideoDecoderFactory(shared.eglBaseContext))
            .createPeerConnectionFactory()

        val iceServers = listOf(
            PeerConnection.IceServer.builder("stun:stun.l.google.com:19302")
                .createIceServer()
        )

        pc = factory!!.createPeerConnection(
            PeerConnection.RTCConfiguration(iceServers).apply {
                sdpSemantics = PeerConnection.SdpSemantics.UNIFIED_PLAN
            },
            object : PeerConnection.Observer {
                override fun onIceCandidate(c: IceCandidate) {
                    CameraCapture.sendWebRtcSignal(
                        2 /* ICE */, remoteUid, "",
                        "${c.sdpMid}\n${c.sdpMLineIndex}\n${c.sdp}")
                }
                override fun onAddTrack(
                    r: RtpReceiver,
                    streams: Array<out MediaStream>?,
                ) {
                    Log.i(TAG, "remote track added: ${r.track()?.kind()}")
                }
                override fun onIceConnectionChange(
                    s: PeerConnection.IceConnectionState,
                ) {
                    Log.i(TAG, "ICE: $s")
                    when (s) {
                        PeerConnection.IceConnectionState.CONNECTED ->
                            Log.i(TAG, "connected to $remoteUid!")
                        PeerConnection.IceConnectionState.FAILED ->
                            stop()
                        else -> {}
                    }
                }
                override fun onSignalingChange(s: PeerConnection.SignalingState) {}
                override fun onIceGatheringChange(s: PeerConnection.IceGatheringState) {}
                override fun onIceConnectionReceivingChange(b: Boolean) {}
                override fun onIceCandidatesRemoved(c: Array<out IceCandidate>?) {}
                override fun onAddStream(s: MediaStream?) {}
                override fun onRemoveStream(s: MediaStream?) {}
                override fun onDataChannel(d: DataChannel?) {}
                override fun onRenegotiationNeeded() {}
            }) ?: run {
            Log.e(TAG, "createPeerConnection failed")
            return
        }

        // Set remote SDP offer
        val offer = SessionDescription(SessionDescription.Type.OFFER, offerSdp)
        pc!!.setRemoteDescription(LogSdpObs("setRemote"), offer)

        // Create and send SDP answer
        pc!!.createAnswer(object : SdpObserver {
            override fun onCreateSuccess(answer: SessionDescription) {
                Log.i(TAG, "answer created (${answer.description.length} B)")
                pc!!.setLocalDescription(LogSdpObs("setLocal"), answer)
                CameraCapture.sendWebRtcSignal(
                    1 /* ANSWER */, remoteUid, "", answer.description)
                running = true
                Log.i(TAG, "answer sent to $remoteUid")
            }
            override fun onCreateFailure(e: String) {
                Log.e(TAG, "createAnswer failed: $e")
            }
            override fun onSetSuccess() {}
            override fun onSetFailure(e: String) {}
        }, MediaConstraints())
    }

    // ── helpers ───────────────────────────────────────────────────────────────

    private fun parseIce(payload: String): IceCandidate? {
        val parts = payload.split("\n", limit = 3)
        if (parts.size < 3) return null
        return IceCandidate(
            parts[0],
            parts[1].toIntOrNull() ?: return null,
            parts[2],
        )
    }

    fun stop() {
        if (!running) return
        running = false
        pc?.close(); pc = null
        factory?.dispose(); factory = null
        eglBase?.release(); eglBase = null
        Log.i(TAG, "receiver stopped")
    }

    private var appCtx: Context? = null
    fun init(ctx: Context) { appCtx = ctx.applicationContext }
    private fun appContext(): Context = appCtx!!

    private class LogSdpObs(private val label: String) : SdpObserver {
        override fun onSetSuccess() { Log.d(TAG, "$label ok") }
        override fun onSetFailure(e: String) { Log.e(TAG, "$label fail: $e") }
        override fun onCreateSuccess(s: SessionDescription?) {}
        override fun onCreateFailure(e: String) {}
    }
}

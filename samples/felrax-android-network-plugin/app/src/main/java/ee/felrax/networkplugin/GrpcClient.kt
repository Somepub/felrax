package ee.felrax.networkplugin

import felrax_message.FelraxMessage

class GrpcClient(
    endpoint: String,
    accessToken: String,
    cachePath: String,
    listener: (FelraxMessage.Envelope, NetworkIngressSource) -> Unit,
    onStreamConnected: (Long) -> Unit = {},
    onStreamDisconnected: (Long) -> Unit = {}
) {
    private val engine = NativeNetworkEngine(
        endpoint,
        accessToken,
        cachePath,
        object : NativeNetworkEngine.Listener {
            override fun onInbound(
                envelope: FelraxMessage.Envelope,
                source: NetworkIngressSource
            ) = listener(envelope, source)
            override fun onConnected(generation: Long) = onStreamConnected(generation)
            override fun onDisconnected(generation: Long) = onStreamDisconnected(generation)
        }
    )

    fun start() = engine.start()

    fun sendEnvelope(envelope: FelraxMessage.Envelope) = engine.send(envelope)

    fun setHostAvailable(available: Boolean) = engine.setHostAvailable(available)

    fun reconnectNow(reason: String) {
        android.util.Log.i(TAG, "Network transport recovery requested: $reason")
    }

    fun stop() = engine.close()

    private companion object {
        const val TAG = "felrax-plugin-network"
    }
}

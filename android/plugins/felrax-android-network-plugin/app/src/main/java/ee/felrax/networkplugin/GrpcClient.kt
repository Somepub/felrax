package ee.felrax.networkplugin

import felrax_message.FelraxMessage

class GrpcClient(
    host: String,
    port: Int = 50051,
    cachePath: String,
    listener: (FelraxMessage.Envelope, NetworkIngressSource) -> Unit,
    onStreamConnected: (Long) -> Unit = {},
    onStreamDisconnected: (Long) -> Unit = {}
) {
    private val engine = NativeNetworkEngine(
        "$host:$port",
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

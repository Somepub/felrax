package ee.felrax.networkplugin

import felrax_message.FelraxMessage

enum class NetworkIngressSource(val wireName: String) {
    STREAM("stream"),
    HISTORY("history"),
    CACHE("cache"),
    CONTROL("control");

    companion object {
        fun fromNative(value: Int): NetworkIngressSource = entries.getOrElse(value) { CONTROL }
    }
}

class NativeNetworkEngine(
    private val address: String,
    private val accessToken: String,
    private val cachePath: String,
    private val listener: Listener
) : AutoCloseable {
    interface Listener {
        fun onInbound(envelope: FelraxMessage.Envelope, source: NetworkIngressSource)
        fun onConnected(generation: Long)
        fun onDisconnected(generation: Long)
    }

    private var handle = 0L

    fun start() {
        check(handle == 0L) { "network engine is already started" }
        handle = nativeStart(address, accessToken, cachePath, this)
        check(handle != 0L) { "failed to start native network engine" }
    }

    fun send(envelope: FelraxMessage.Envelope) {
        val current = handle
        if (current != 0L) nativeSend(current, envelope.toByteArray())
    }

    fun setHostAvailable(available: Boolean) {
        handle.takeIf { it != 0L }?.let { nativeSetHostAvailable(it, available) }
    }

    private fun onInbound(bytes: ByteArray, source: Int) {
        try {
            listener.onInbound(
                FelraxMessage.Envelope.parseFrom(bytes),
                NetworkIngressSource.fromNative(source)
            )
        } catch (error: Throwable) {
            android.util.Log.e(TAG, "Ignoring malformed native inbound envelope", error)
        }
    }

    private fun onConnected(generation: Long) = listener.onConnected(generation)

    private fun onDisconnected(generation: Long) = listener.onDisconnected(generation)

    override fun close() {
        val current = handle
        handle = 0L
        if (current != 0L) nativeStop(current)
    }

    private companion object {
        const val TAG = "felrax-plugin-network"

        init {
            System.loadLibrary("felrax_android_network_engine")
        }

        @JvmStatic private external fun nativeStart(
            address: String,
            accessToken: String,
            cachePath: String,
            callback: NativeNetworkEngine
        ): Long
        @JvmStatic private external fun nativeSend(handle: Long, envelope: ByteArray)
        @JvmStatic private external fun nativeSetHostAvailable(handle: Long, available: Boolean)
        @JvmStatic private external fun nativeStop(handle: Long)
    }
}

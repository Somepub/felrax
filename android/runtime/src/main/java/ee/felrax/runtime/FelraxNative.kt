package ee.felrax.runtime

import android.content.Context

object FelraxNative {
    init {
        System.loadLibrary("felrax_android")
    }
    external fun pluginRequest(handle: Long, request: ByteArray): ByteArray
    external fun waitPluginEvent(handle: Long, sessionId: Long, timeoutMillis: Long): ByteArray?
    external fun waitNotification(timeoutMillis: Long): ByteArray?
    external fun pluginDisconnected(pluginId: String)
    external fun isReady(): Boolean
    external fun isRuntimeRunning(): Boolean
    external fun registerTrustedWebUi(pluginId: String): Boolean
    external fun registerTrustedTransport(pluginId: String): Boolean
    external fun dispatchExternalLocation(
        latitude: Double,
        longitude: Double,
        altitude: Double,
        speed: Double,
        headingDeg: Double,
        timestamp: Long,
    ): Boolean
    external fun startRuntime(
        context: Context,
        dataDir: String,
        activateEmbeddedTransport: Boolean,
    ): Boolean
    external fun startRuntimeWithProtocol(
        context: Context,
        dataDir: String,
        activateEmbeddedTransport: Boolean,
        protocol: Int,
    ): Boolean
    external fun notifyNetworkChanged()
}

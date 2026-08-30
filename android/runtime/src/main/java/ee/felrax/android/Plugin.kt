package ee.felrax.android

import android.content.Context

object PluginNative {
    init {
        System.loadLibrary("felrax_android")
    }
    external fun pluginRequest(handle: Long, request: ByteArray): ByteArray
    external fun pollPluginEvent(handle: Long, sessionId: Long): ByteArray?
    external fun waitPluginEvent(handle: Long, sessionId: Long, timeoutMillis: Long): ByteArray?
    external fun pluginDisconnected(pluginId: String)
    external fun isReady(): Boolean
    external fun registerTrustedWebUi(pluginId: String): Boolean
    external fun registerTrustedTransport(pluginId: String): Boolean
    external fun startRuntime(
        context: Context,
        dataDir: String,
        activateEmbeddedTransport: Boolean,
    ): Boolean
}

package ee.felrax.android

object PluginNative {
    init {
        System.loadLibrary("felrax_android")
    }
    external fun pluginRequest(handle: Long, request: ByteArray): ByteArray
    external fun pollPluginEvent(handle: Long, sessionId: Long): ByteArray?
    external fun isReady(): Boolean
}

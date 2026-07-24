package ee.felrax.android

object PluginNative {
    init {
        System.loadLibrary("felrax_android")
    }
    external fun sendMessage(handle: Long, envelope: ByteArray): ByteArray
    external fun pollEvent(handle: Long): ByteArray?
    external fun isReady(): Boolean
}

package ee.felrax.android.ipc

import android.app.Service
import android.content.Intent
import android.os.IBinder
import ee.felrax.android.PluginNative

class FelraxBusService : Service() {
    private val binder = object : IFelraxBus.Stub() {
        override fun sendPluginRequest(busHandle: Long, request: ByteArray): ByteArray {
            if (!PluginNative.isReady()) return ByteArray(0)
            return PluginNative.pluginRequest(busHandle, request)
        }

        override fun pollPluginEvent(busHandle: Long, sessionId: Long): ByteArray? {
            if (!PluginNative.isReady()) return null
            return PluginNative.pollPluginEvent(busHandle, sessionId)
        }

        override fun waitPluginEvent(
            busHandle: Long,
            sessionId: Long,
            timeoutMillis: Long
        ): ByteArray? {
            if (!PluginNative.isReady()) return null
            return PluginNative.waitPluginEvent(busHandle, sessionId, timeoutMillis)
        }

    }

    override fun onBind(intent: Intent): IBinder = binder
}

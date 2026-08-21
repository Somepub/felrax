package ee.felrax.sdk

import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.ServiceConnection
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.util.Log
import ee.felrax.android.ipc.IFelraxBus
import felrax_message.FelraxMessage

class FelraxBusClient private constructor(
    private val ctx: Context,
    private val bus: IFelraxBus,
    val busHandle: Long
) {
    var TAG = "felrax-sdk"

    fun close() {}

    /** Sends one UTF-8 JSON request using Felrax Plugin API v1. */
    fun pluginRequest(json: String): String {
        val response = bus.sendPluginRequest(busHandle, json.toByteArray(Charsets.UTF_8))
        return response.toString(Charsets.UTF_8)
    }

    /** Returns the next UTF-8 JSON plugin event, or null when the queue is empty. */
    fun pollPluginEvent(sessionId: Long): String? =
        bus.pollPluginEvent(busHandle, sessionId)?.toString(Charsets.UTF_8)

    fun waitPluginEvent(sessionId: Long, timeoutMillis: Long): String? =
        bus.waitPluginEvent(busHandle, sessionId, timeoutMillis)?.toString(Charsets.UTF_8)

    companion object {
        private val handler = android.os.Handler(android.os.Looper.getMainLooper())

        fun connect(
            context: Context,
            hostPackage: String,
            busHandle: Long,
            onConnected: (FelraxBusClient) -> Unit,
            onDisconnected: (() -> Unit)? = null,
            onError: (Throwable) -> Unit
        ): ServiceConnection {

            val appCtx = context.applicationContext
            val handler = Handler(Looper.getMainLooper())
            val intent = Intent("ee.felrax.android.ipc.BIND_BUS").apply {
                setPackage(hostPackage)
            }

            lateinit var conn: ServiceConnection

            fun bind() {
                val ok = appCtx.bindService(intent, conn, Context.BIND_AUTO_CREATE)
                if (!ok) {
                    handler.postDelayed({ bind() }, 1000)
                }
            }

            conn = object : ServiceConnection {
                override fun onServiceConnected(name: ComponentName, service: IBinder) {
                    try {
                        val bus = IFelraxBus.Stub.asInterface(service)
                        val client = FelraxBusClient(appCtx, bus, busHandle)
                        onConnected(client)
                    } catch (t: Throwable) {
                        onError(t)
                        handler.postDelayed({ bind() }, 1000)
                    }
                }

                override fun onServiceDisconnected(name: ComponentName) {
                    Log.w("felrax-sdk", "Bus disconnected, retrying")
                    onDisconnected?.invoke()
                    handler.postDelayed({ bind() }, 1000)
                }
            }

            bind()
            return conn
        }

    }
}

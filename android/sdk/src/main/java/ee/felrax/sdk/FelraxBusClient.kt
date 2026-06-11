package ee.felrax.sdk

import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.ServiceConnection
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.util.Log
import java.util.concurrent.CopyOnWriteArrayList
import ee.felrax.android.ipc.IFelraxBus
import ee.felrax.android.ipc.IFelraxBusListener
import felrax_message.FelraxMessage

class FelraxBusClient private constructor(
    private val ctx: Context,
    private val bus: IFelraxBus,
    val busHandle: Long
) {
    var TAG = "felrax-sdk"
    private val listeners = CopyOnWriteArrayList<(FelraxMessage.Envelope) -> Unit>()

    private val stubListener = object : IFelraxBusListener.Stub() {
        override fun onEvent(envelope: ByteArray) {
            val env = FelraxMessage.Envelope.parseFrom(envelope)
            for (l in listeners) l(env)
        }
    }

    fun close() {
        try { bus.unregisterListener(busHandle, stubListener) } catch (_: Throwable) {}
    }

    fun addEventListener(fn: (FelraxMessage.Envelope) -> Unit) {
        listeners.add(fn)
    }

    fun send(_env: FelraxMessage.Envelope): FelraxMessage.Envelope? {
        val out = bus.sendMessage(busHandle, _env.toByteArray())
        if (out == null) {
            Log.w(TAG, "sendMessage returned null; binder may be disconnected")
            throw android.os.DeadObjectException("sendMessage returned null")
        }
        return FelraxMessage.Envelope.parseFrom(out)
    }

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
                        bus.registerListener(busHandle, client.stubListener)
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

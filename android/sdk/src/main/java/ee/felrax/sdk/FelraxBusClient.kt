package ee.felrax.sdk

import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.ServiceConnection
import android.os.IBinder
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

    fun send(_env: FelraxMessage.Envelope): FelraxMessage.Envelope {
        Log.i(TAG, "Got new Envelope: {${_env.event}}")
        val out = bus.sendMessage(busHandle, _env.toByteArray())
        val env = FelraxMessage.Envelope.parseFrom(out)
        Log.i(TAG, "Got new Envelope: {${env.event}}")
        return env
    }

    companion object {
        private val handler = android.os.Handler(android.os.Looper.getMainLooper())
        fun try_connect(busHandle: Long, onConnected: (FelraxBusClient) -> Unit, onError: (Throwable) -> Unit, appCtx: Context, service: IBinder) {
            try {
                val bus = IFelraxBus.Stub.asInterface(service)
                val client = FelraxBusClient(appCtx, bus, busHandle)
                bus.registerListener(busHandle, client.stubListener)
                onConnected(client)
            } catch (t: Throwable) {
                onError(t)
            }
        }
        fun connect(
            context: Context,
            hostPackage: String,
            busHandle: Long,
            onConnected: (FelraxBusClient) -> Unit,
            onError: (Throwable) -> Unit
        ): ServiceConnection {
            val retryMs: Long = 1000
            val appCtx = context.applicationContext
            val intent = Intent("ee.felrax.android.ipc.BIND_BUS").apply { setPackage(hostPackage) }

            val conn = object : ServiceConnection {
                override fun onServiceConnected(name: ComponentName, service: IBinder) {
                    try_connect(busHandle, onConnected, onError, appCtx, service)
                }

                override fun onServiceDisconnected(name: ComponentName) {
                    Log.i("felrax-sdk", "Faild to connect to service, retrying..")
                    handler.postDelayed({
                        if (bus == null) {
                            Log.w("felrax-sdk", "Bus not usable yet, retrying")
                            try {
                                busConn?.let { unbindService(it) }
                            } catch (_: Throwable) {}
                            busConn = null
                            connectBusWithRetry()
                        }
                    }, retryMs)
                }
            }

            val ok = appCtx.bindService(intent, conn, Context.BIND_AUTO_CREATE)
            if (!ok) onError(IllegalStateException("bindService returned false"))
            return conn
        }
    }
}

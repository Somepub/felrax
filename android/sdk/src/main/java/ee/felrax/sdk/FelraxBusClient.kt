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
import ee.felrax.android.ipc.IFelraxPluginEventCallback

class FelraxBusConnection internal constructor(
    private val appContext: Context,
    private val intent: Intent,
    private val busHandle: Long,
    private val onConnected: (FelraxBusClient) -> Unit,
    private val onDisconnected: (() -> Unit)?,
    private val onError: (Throwable) -> Unit
) : ServiceConnection, AutoCloseable {
    private val handler = Handler(Looper.getMainLooper())
    private var bound = false
    private var closed = false
    private val retry = Runnable { bind() }

    @Synchronized
    fun bind() {
        if (closed || bound) return
        try {
            bound = appContext.bindService(intent, this, Context.BIND_AUTO_CREATE)
            if (!bound) scheduleRetry()
        } catch (t: Throwable) {
            onError(t)
            scheduleRetry()
        }
    }

    override fun onServiceConnected(name: ComponentName, service: IBinder) {
        if (closed) return
        try {
            onConnected(
                FelraxBusClient(
                    IFelraxBus.Stub.asInterface(service),
                    busHandle
                )
            )
        } catch (t: Throwable) {
            onError(t)
            releaseBinding()
            scheduleRetry()
        }
    }

    override fun onServiceDisconnected(name: ComponentName) {
        if (closed) return
        Log.w("felrax-sdk", "Bus disconnected; waiting for Android to reconnect it")
        onDisconnected?.invoke()
    }

    override fun onBindingDied(name: ComponentName) {
        if (closed) return
        Log.w("felrax-sdk", "Bus binding died, reconnecting")
        onDisconnected?.invoke()
        releaseBinding()
        scheduleRetry()
    }

    override fun onNullBinding(name: ComponentName) {
        if (closed) return
        onError(IllegalStateException("Felrax bus returned a null binding"))
        releaseBinding()
        scheduleRetry()
    }

    @Synchronized
    private fun scheduleRetry() {
        if (closed) return
        handler.removeCallbacks(retry)
        handler.postDelayed(retry, 1_000)
    }

    @Synchronized
    private fun releaseBinding() {
        if (!bound) return
        try {
            appContext.unbindService(this)
        } catch (_: Throwable) {
        }
        bound = false
    }

    @Synchronized
    override fun close() {
        if (closed) return
        closed = true
        handler.removeCallbacks(retry)
        releaseBinding()
    }
}

class FelraxBusClient internal constructor(
    private val bus: IFelraxBus,
    val busHandle: Long
) {
    var TAG = "felrax-sdk"

    fun close() {}

    fun registerTrustedWebUi(pluginId: String): Boolean =
        bus.registerTrustedWebUi(busHandle, pluginId)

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

    fun subscribePluginEvents(sessionId: Long, listener: (String) -> Unit): AutoCloseable {
        val callback = object : IFelraxPluginEventCallback.Stub() {
            override fun onPluginEvent(event: ByteArray) {
                listener(event.toString(Charsets.UTF_8))
            }
        }
        bus.subscribePluginEvents(busHandle, sessionId, callback)
        return AutoCloseable {
            try {
                bus.unsubscribePluginEvents(callback)
            } catch (_: Throwable) {
            }
        }
    }

    companion object {
        fun connect(
            context: Context,
            hostPackage: String,
            busHandle: Long,
            onConnected: (FelraxBusClient) -> Unit,
            onDisconnected: (() -> Unit)? = null,
            onError: (Throwable) -> Unit
        ): FelraxBusConnection {
            val appCtx = context.applicationContext
            val intent = Intent().setComponent(
                ComponentName(
                    hostPackage,
                    "ee.felrax.android.ipc.FelraxBusService",
                ),
            )
            return FelraxBusConnection(
                appCtx,
                intent,
                busHandle,
                onConnected,
                onDisconnected,
                onError
            ).also { it.bind() }
        }
    }
}

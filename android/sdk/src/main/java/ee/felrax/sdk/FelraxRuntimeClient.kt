package ee.felrax.sdk

import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.ServiceConnection
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import ee.felrax.android.ipc.IFelraxRuntime
import ee.felrax.android.ipc.IFelraxRuntimeEventCallback

class FelraxRuntimeConnection internal constructor(
    private val appContext: Context,
    private val intent: Intent,
    private val onConnected: (FelraxRuntimeClient) -> Unit,
    private val onDisconnected: (() -> Unit)?,
    private val onError: (Throwable) -> Unit,
) : ServiceConnection, AutoCloseable {
    private val handler = Handler(Looper.getMainLooper())
    private var bound = false
    private var closed = false
    private var retryAttempt = 0
    private val retry = Runnable { bind() }

    @Synchronized
    fun bind() {
        if (closed || bound) return
        try {
            bound = appContext.bindService(intent, this, Context.BIND_AUTO_CREATE)
            if (!bound) scheduleRetry()
        } catch (error: Throwable) {
            onError(error)
            scheduleRetry()
        }
    }

    override fun onServiceConnected(name: ComponentName, service: IBinder) {
        if (closed) {
            releaseBinding()
            return
        }
        try {
            retryAttempt = 0
            onConnected(FelraxRuntimeClient(IFelraxRuntime.Stub.asInterface(service)))
        } catch (error: Throwable) {
            onError(error)
            releaseBinding()
            scheduleRetry()
        }
    }

    override fun onServiceDisconnected(name: ComponentName) {
        if (closed) return
        synchronized(this) { bound = false }
        onDisconnected?.invoke()
        scheduleRetry()
    }

    override fun onBindingDied(name: ComponentName) {
        if (closed) {
            releaseBinding()
            return
        }
        onDisconnected?.invoke()
        releaseBinding()
        scheduleRetry()
    }

    override fun onNullBinding(name: ComponentName) {
        if (closed) {
            releaseBinding()
            return
        }
        onError(IllegalStateException("Felrax runtime returned a null binding"))
        releaseBinding()
        scheduleRetry()
    }

    @Synchronized
    private fun scheduleRetry() {
        if (!closed) {
            handler.removeCallbacks(retry)
            val attempt = retryAttempt.coerceAtMost(5)
            val delay = (1_000L shl attempt).coerceAtMost(30_000L)
            retryAttempt = (retryAttempt + 1).coerceAtMost(6)
            handler.postDelayed(retry, delay)
        }
    }

    @Synchronized
    private fun releaseBinding() {
        if (!bound) return
        runCatching { appContext.unbindService(this) }
        bound = false
    }

    @Synchronized
    override fun close() {
        if (closed) return
        closed = true
        retryAttempt = 0
        handler.removeCallbacks(retry)
        releaseBinding()
    }
}

class FelraxRuntimeClient internal constructor(
    private val runtime: IFelraxRuntime,
) {
    fun protocolVersion(): Int = runtime.protocolVersion()

    fun isReady(): Boolean = runtime.isReady()

    fun attachUi(token: IBinder) = runtime.attachUi(token)

    fun detachUi(token: IBinder) = runtime.detachUi(token)

    fun setUiVisible(token: IBinder, visible: Boolean) = runtime.setUiVisible(token, visible)

    fun registerTrustedWebUi(pluginId: String): Boolean = runtime.registerTrustedWebUi(pluginId)

    fun sendRequest(busHandle: Long, request: ByteArray): ByteArray =
        runtime.sendRequest(busHandle, request)

    fun pluginDisconnected(pluginId: String) = runtime.pluginDisconnected(pluginId)

    fun sendJsonRequest(busHandle: Long, json: String): String =
        sendRequest(busHandle, json.toByteArray(Charsets.UTF_8)).toString(Charsets.UTF_8)

    fun subscribeEvents(
        busHandle: Long,
        sessionId: Long,
        listener: (ByteArray) -> Unit,
    ): AutoCloseable {
        val callback = object : IFelraxRuntimeEventCallback.Stub() {
            override fun onRuntimeEvent(id: Long, event: ByteArray) {
                if (id == sessionId) listener(event)
            }
        }
        runtime.subscribeEvents(busHandle, sessionId, callback)
        return AutoCloseable {
            runCatching { runtime.unsubscribeEvents(busHandle, sessionId, callback) }
        }
    }

    companion object {
        const val ACTION_BIND_RUNTIME = "ee.felrax.runtime.BIND_RUNTIME"

        fun connect(
            context: Context,
            hostPackage: String,
            onConnected: (FelraxRuntimeClient) -> Unit,
            onDisconnected: (() -> Unit)? = null,
            onError: (Throwable) -> Unit,
        ): FelraxRuntimeConnection {
            val intent = Intent(ACTION_BIND_RUNTIME).setComponent(
                ComponentName(hostPackage, "ee.felrax.runtime.FelraxRuntimeService"),
            )
            return FelraxRuntimeConnection(
                context.applicationContext,
                intent,
                onConnected,
                onDisconnected,
                onError,
            ).also(FelraxRuntimeConnection::bind)
        }
    }
}

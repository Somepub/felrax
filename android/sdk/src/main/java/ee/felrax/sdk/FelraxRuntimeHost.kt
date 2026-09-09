package ee.felrax.sdk

import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.os.Build
import android.os.IBinder

class FelraxRuntimeHost(
    context: Context,
    private val hostPackage: String = context.packageName,
) : AutoCloseable {
    private val appContext = context.applicationContext
    private var connection: FelraxRuntimeConnection? = null
    private var client: FelraxRuntimeClient? = null
    private var uiToken: IBinder? = null
    @Volatile private var desiredUiVisible = false

    @Synchronized
    fun startService(
        serverUrl: String? = null,
        attachUi: Boolean = false,
        killProcessOnExit: Boolean = false,
    ) {
        val intent = serviceIntent().apply {
            serverUrl?.takeIf(String::isNotBlank)?.let {
                putExtra(EXTRA_SERVER_URL, it)
            }
            putExtra(EXTRA_UI_ATTACHED, attachUi)
            putExtra(EXTRA_KILL_PROCESS, killProcessOnExit)
        }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            appContext.startForegroundService(intent)
        } else {
            appContext.startService(intent)
        }
    }

    @Synchronized
    fun bind(
        uiToken: IBinder? = null,
        onConnected: ((FelraxRuntimeClient) -> Unit)? = null,
        onDisconnected: (() -> Unit)? = null,
        onError: (Throwable) -> Unit = {},
    ) {
        connection?.close()
        this.uiToken = uiToken
        connection = FelraxRuntimeClient.connect(
            context = appContext,
            hostPackage = hostPackage,
            onConnected = { client ->
                this.client = client
                uiToken?.let {
                    client.attachUi(it)
                    client.setUiVisible(it, desiredUiVisible)
                }
                onConnected?.invoke(client)
            },
            onDisconnected = {
                this.client = null
                onDisconnected?.invoke()
            },
            onError = onError,
        )
    }

    @Synchronized
    fun start(
        serverUrl: String? = null,
        uiToken: IBinder? = null,
        attachUi: Boolean = uiToken != null,
        killProcessOnExit: Boolean = false,
        onConnected: ((FelraxRuntimeClient) -> Unit)? = null,
        onDisconnected: (() -> Unit)? = null,
        onError: (Throwable) -> Unit = {},
    ) {
        startService(serverUrl, attachUi, killProcessOnExit)
        bind(uiToken, onConnected, onDisconnected, onError)
    }

    fun requestExit(killProcessOnExit: Boolean = false) {
        val intent = serviceIntent().setAction(ACTION_EXIT).apply {
            putExtra(EXTRA_KILL_PROCESS, killProcessOnExit)
        }
        runCatching {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                appContext.startForegroundService(intent)
            } else {
                appContext.startService(intent)
            }
        }
    }

    fun setUiVisible(visible: Boolean) {
        synchronized(this) {
            desiredUiVisible = visible
            val token = uiToken ?: return
            runCatching { client?.setUiVisible(token, visible) }
        }
    }

    override fun close() {
        synchronized(this) {
            client?.let { runtimeClient ->
                uiToken?.let { token -> runCatching { runtimeClient.detachUi(token) } }
            }
            client = null
            connection?.close()
            connection = null
            uiToken = null
            desiredUiVisible = false
        }
    }

    private fun serviceIntent(): Intent = Intent().setComponent(
        ComponentName(hostPackage, RUNTIME_SERVICE_CLASS),
    )

    companion object {
        const val ACTION_EXIT = "ee.felrax.runtime.action.EXIT"
        const val EXTRA_SERVER_URL = "felrax.serverUrl"
        const val EXTRA_KILL_PROCESS = "felrax.killProcessOnExit"
        const val EXTRA_UI_ATTACHED = "felrax.uiAttached"
        private const val RUNTIME_SERVICE_CLASS = "ee.felrax.runtime.FelraxRuntimeService"
    }
}

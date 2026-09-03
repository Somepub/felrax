package ee.felrax.webview

import android.content.Context
import android.os.BatteryManager
import android.os.Debug
import android.os.Process
import android.os.PowerManager
import android.webkit.JavascriptInterface
import android.webkit.WebView
import android.view.inputmethod.InputMethodManager
import ee.felrax.sdk.FelraxBusClient
import org.json.JSONObject
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicBoolean

internal class FelraxWebViewBridge(
    private val webView: WebView,
    private val onError: (String) -> Unit,
) : AutoCloseable {
    private val executor = Executors.newSingleThreadExecutor()
    private val clientMonitor = Object()
    private val subscriptions = ConcurrentHashMap<Long, AutoCloseable>()
    private val subscriptionListeners = ConcurrentHashMap<Long, (String) -> Unit>()
    private val closed = AtomicBoolean(false)
    @Volatile private var client: FelraxBusClient? = null
    private var browserSessionId: Long? = null
    private var nativeSessionId: Long? = null
    private var connectRequest: JSONObject? = null
    private var lastCpuNanos = 0L
    private var lastWallNanos = 0L

    fun attach(client: FelraxBusClient) {
        synchronized(clientMonitor) {
            this.client = client
            clientMonitor.notifyAll()
        }
        executor.execute {
            if (ensureSession()) restoreSubscriptions()
        }
        emitStatus("connected")
    }

    fun detach() {
        synchronized(clientMonitor) {
            client = null
            clientMonitor.notifyAll()
        }
        subscriptions.values.toList().forEach(AutoCloseable::close)
        subscriptions.clear()
        emitStatus("disconnected")
    }

    @JavascriptInterface
    fun request(id: String, requestJson: String) {
        executor.execute {
            try {
                val request = JSONObject(requestJson)
                val response = sendRequest(request)
                evaluate("__felraxHostResponse", id, response)
            } catch (error: Throwable) {
                val response = JSONObject()
                    .put("ok", false)
                    .put(
                        "error",
                        JSONObject()
                            .put("code", "hostUnavailable")
                            .put(
                                "message",
                                error.message ?: "Felrax native host is unavailable",
                            ),
                    )
                    .toString()
                evaluate("__felraxHostResponse", id, response)
                onError(error.message ?: "Felrax native host is unavailable")
            }
        }
    }

    @JavascriptInterface
    fun subscribe(sessionId: String) {
        val value = sessionId.toLongOrNull() ?: return
        executor.execute {
            if (browserSessionId == value) {
                subscriptionListeners[value] = { event ->
                    evaluate("__felraxHostEvent", sessionId, event)
                }
                restoreSubscription(value)
            }
        }
    }

    @JavascriptInterface
    fun unsubscribe(sessionId: String) {
        sessionId.toLongOrNull()?.let {
            subscriptionListeners.remove(it)
            subscriptions.remove(it)?.close()
        }
    }

    @JavascriptInterface
    fun reportStartupError(message: String) = onError(message)

    @JavascriptInterface
    fun showKeyboard() {
        webView.post {
            webView.isFocusableInTouchMode = true
            webView.requestFocus()
            val input = webView.context.getSystemService(Context.INPUT_METHOD_SERVICE)
                as? InputMethodManager
            input?.showSoftInput(webView, InputMethodManager.SHOW_IMPLICIT)
        }
    }

    @JavascriptInterface
    fun hideKeyboard() {
        webView.post {
            val input = webView.context.getSystemService(Context.INPUT_METHOD_SERVICE)
                as? InputMethodManager
            input?.hideSoftInputFromWindow(webView.windowToken, 0)
        }
    }

    @JavascriptInterface
    @Synchronized
    fun powerSnapshot(): String {
        val nowWall = System.nanoTime()
        val nowCpu = Process.getElapsedCpuTime() * 1_000_000L
        val cpu = if (lastWallNanos == 0L || nowWall <= lastWallNanos) {
            null
        } else {
            ((nowCpu - lastCpuNanos).toDouble() / (nowWall - lastWallNanos).toDouble() * 100.0)
                .coerceIn(0.0, 100.0)
        }
        lastWallNanos = nowWall
        lastCpuNanos = nowCpu
        val memoryInfo = Debug.MemoryInfo()
        Debug.getMemoryInfo(memoryInfo)
        val memory = memoryInfo.totalPss.toLong() * 1024L
        val battery = (webView.context.getSystemService(Context.BATTERY_SERVICE) as? BatteryManager)
            ?.getIntProperty(BatteryManager.BATTERY_PROPERTY_CAPACITY)
            ?.takeIf { it in 0..100 }
        val interactive = (webView.context.getSystemService(Context.POWER_SERVICE) as? PowerManager)
            ?.isInteractive ?: true
        return JSONObject()
            .put("cpuPercent", cpu)
            .put("memoryBytes", memory)
            .put("batteryPercent", battery)
            .put("activity", if (interactive) "Foreground" else "Background")
            .toString()
    }

    private fun registerPlugin(pluginId: String) {
        repeat(STARTUP_ATTEMPTS) {
            if (requireClient().registerTrustedWebUi(pluginId)) return
            Thread.sleep(STARTUP_RETRY_MS)
        }
        error("Felrax native runtime did not become ready")
    }

    private fun requireClient(): FelraxBusClient {
        synchronized(clientMonitor) {
            val deadline = System.currentTimeMillis() + CLIENT_WAIT_MS
            while (client == null && !closed.get()) {
                val remaining = deadline - System.currentTimeMillis()
                if (remaining <= 0L) break
                clientMonitor.wait(remaining)
            }
            return client ?: error("Felrax native bus is disconnected")
        }
    }

    private fun sendRequest(request: JSONObject): String {
        if (request.optString("type") == "connect") {
            registerPlugin(request.getString("pluginId"))
            val response = requireClient().pluginRequest(request.toString())
            val envelope = JSONObject(response)
            if (envelope.optBoolean("ok")) {
                val sessionId = envelope.getLong("sessionId")
                browserSessionId = sessionId
                nativeSessionId = sessionId
                connectRequest = JSONObject(request.toString())
                restoreSubscriptions()
            }
            return response
        }

        val browserSession = browserSessionId
        if (browserSession != null && request.optLong("sessionId", -1L) != browserSession) {
            return invalidSessionResponse(request)
        }
        val response = requireClient().pluginRequest(withNativeSession(request).toString())
        if (!isInvalidSession(response) || !restoreSession()) return response
        return requireClient().pluginRequest(withNativeSession(request).toString())
    }

    private fun withNativeSession(request: JSONObject): JSONObject =
        JSONObject(request.toString()).apply {
            nativeSessionId?.let { put("sessionId", it) }
        }

    private fun restoreSession(): Boolean {
        val request = connectRequest ?: return false
        registerPlugin(request.getString("pluginId"))
        request.put("requestId", "webview-reconnect-${System.nanoTime()}")
        val response = JSONObject(requireClient().pluginRequest(request.toString()))
        if (!response.optBoolean("ok")) return false
        nativeSessionId = response.getLong("sessionId")
        restoreSubscriptions()
        return true
    }

    private fun ensureSession(): Boolean {
        if (connectRequest == null || nativeSessionId == null) return true
        val heartbeat = JSONObject()
            .put("type", "heartbeat")
            .put("requestId", "webview-session-check-${System.nanoTime()}")
            .put("sessionId", nativeSessionId)
        val response = requireClient().pluginRequest(heartbeat.toString())
        return when {
            isInvalidSession(response) -> restoreSession()
            JSONObject(response).optBoolean("ok") -> true
            else -> false
        }
    }

    private fun isInvalidSession(response: String): Boolean = runCatching {
        val error = JSONObject(response).optJSONObject("error")
        error?.optString("code") == "invalidSession"
    }.getOrDefault(false)

    private fun invalidSessionResponse(request: JSONObject): String = JSONObject()
        .put("ok", false)
        .put("requestId", request.optString("requestId"))
        .put(
            "error",
            JSONObject()
                .put("code", "invalidSession")
                .put("message", "Felrax WebView plugin session was replaced"),
        )
        .toString()

    private fun restoreSubscriptions() {
        subscriptionListeners.keys.toList().forEach(::restoreSubscription)
    }

    private fun restoreSubscription(browserSession: Long) {
        val listener = subscriptionListeners[browserSession] ?: return
        val nativeSession = nativeSessionId ?: return
        val client = client ?: return
        subscriptions.remove(browserSession)?.close()
        subscriptions[browserSession] = client.subscribePluginEvents(nativeSession, listener)
    }

    private fun emitStatus(status: String) {
        webView.post {
            webView.evaluateJavascript(
                "globalThis.__felraxHostStatus?.(${JSONObject.quote(status)})",
                null,
            )
        }
    }

    private fun evaluate(function: String, first: String, second: String) {
        webView.post {
            webView.evaluateJavascript(
                "globalThis.$function?.(${JSONObject.quote(first)},${JSONObject.quote(second)})",
                null,
            )
        }
    }

    override fun close() {
        if (!closed.compareAndSet(false, true)) return
        detach()
        subscriptionListeners.clear()
        executor.shutdownNow()
    }

    private companion object {
        const val STARTUP_ATTEMPTS = 600
        const val STARTUP_RETRY_MS = 100L
        const val CLIENT_WAIT_MS = 30_000L
    }
}

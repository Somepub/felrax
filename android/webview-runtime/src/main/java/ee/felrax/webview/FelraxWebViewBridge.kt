package ee.felrax.webview

import android.webkit.JavascriptInterface
import android.webkit.WebView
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
    private val subscriptions = ConcurrentHashMap<Long, AutoCloseable>()
    private val closed = AtomicBoolean(false)
    @Volatile private var client: FelraxBusClient? = null

    fun attach(client: FelraxBusClient) {
        this.client = client
        emitStatus("connected")
    }

    fun detach() {
        client = null
        subscriptions.values.toList().forEach(AutoCloseable::close)
        subscriptions.clear()
        emitStatus("disconnected")
    }

    @JavascriptInterface
    fun request(id: String, requestJson: String) {
        executor.execute {
            try {
                val request = JSONObject(requestJson)
                if (request.optString("type") == "connect") {
                    registerPlugin(request.getString("pluginId"))
                }
                val response = requireClient().pluginRequest(requestJson)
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
            subscriptions.remove(value)?.close()
            subscriptions[value] = requireClient().subscribePluginEvents(value) { event ->
                evaluate("__felraxHostEvent", sessionId, event)
            }
        }
    }

    @JavascriptInterface
    fun unsubscribe(sessionId: String) {
        sessionId.toLongOrNull()?.let { subscriptions.remove(it)?.close() }
    }

    @JavascriptInterface
    fun reportStartupError(message: String) = onError(message)

    private fun registerPlugin(pluginId: String) {
        repeat(STARTUP_ATTEMPTS) {
            if (requireClient().registerTrustedWebUi(pluginId)) return
            Thread.sleep(STARTUP_RETRY_MS)
        }
        error("Felrax native runtime did not become ready")
    }

    private fun requireClient(): FelraxBusClient =
        client ?: error("Felrax native bus is disconnected")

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
        executor.shutdownNow()
    }

    private companion object {
        const val STARTUP_ATTEMPTS = 150
        const val STARTUP_RETRY_MS = 100L
    }
}

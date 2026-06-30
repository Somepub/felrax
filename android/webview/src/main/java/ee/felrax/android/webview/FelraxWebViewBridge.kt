package ee.felrax.android.webview

import android.webkit.JavascriptInterface
import android.webkit.WebView

class FelraxWebViewBridge(
    private val wv: WebView
) {
    var onSend: ((ByteArray) -> Unit)? = null

    fun pushLocation(lat: Double, lon: Double, acc: Double, alt: Double, speed: Double, bearing: Double, time: Long) {
        val js = "if(window._felrax)window._felrax.pushLocation(" +
            "$lat,$lon,$acc,$alt,$speed," +
            "${if (bearing >= 0) bearing else "null"},$time)"
        wv.evaluateJavascript(js, null)
    }

    fun pushEnvelope(bytes: ByteArray) {
        val sb = StringBuilder("if(window._felrax)window._felrax.pushEnvelope(new Uint8Array([")
        bytes.forEachIndexed { i, b ->
            if (i > 0) sb.append(',')
            sb.append(b.toInt() and 0xFF)
        }
        sb.append("]))")
        wv.evaluateJavascript(sb.toString(), null)
    }

    @JavascriptInterface
    fun sendToNative(bytes: ByteArray) { onSend?.invoke(bytes) }
}

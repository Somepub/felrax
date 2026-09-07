package ee.felrax.android.nativewebview

import android.app.Dialog
import android.graphics.Color
import android.graphics.drawable.ColorDrawable
import android.os.Bundle
import android.util.Log
import android.view.Gravity
import android.view.ViewGroup
import android.view.Window
import android.view.WindowManager
import android.webkit.JavascriptInterface
import android.webkit.WebSettings
import android.webkit.WebView
import ee.felrax.android.FelraxActivity

class NativeWebViewDemoActivity : FelraxActivity() {
    private var navigationDialog: Dialog? = null

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
    }

    override fun onNativeUiReady() {
        if (navigationDialog?.isShowing == true || isFinishing || isDestroyed) {
            return
        }
        val navigation = createNavigationWebView()
        navigationDialog = Dialog(this, R.style.FelraxOverlayDialog).apply {
            requestWindowFeature(Window.FEATURE_NO_TITLE)
            setContentView(navigation)
            setCanceledOnTouchOutside(false)
            setCancelable(false)
            setOnShowListener {
                window?.apply {
                    setBackgroundDrawable(ColorDrawable(Color.TRANSPARENT))
                    clearFlags(WindowManager.LayoutParams.FLAG_DIM_BEHIND)
                    addFlags(WindowManager.LayoutParams.FLAG_NOT_TOUCH_MODAL)
                    attributes = attributes.apply { dimAmount = 0f }
                    setGravity(Gravity.TOP)
                    setLayout(ViewGroup.LayoutParams.MATCH_PARENT, navigationHeight())
                }
            }
            show()
        }
    }

    override fun runtimeServerUrl(): String =
        intent.getStringExtra("felrax.serverUrl")?.takeIf(String::isNotBlank)
            ?: DEFAULT_SERVER_URL

    private fun createNavigationWebView(): WebView = WebView(this).apply {
        setBackgroundColor(Color.TRANSPARENT)
        settings.javaScriptEnabled = true
        settings.domStorageEnabled = true
        settings.cacheMode = WebSettings.LOAD_NO_CACHE
        addJavascriptInterface(HostBridge(), "FelraxHost")
        loadDataWithBaseURL(
            "https://felrax.local/",
            """
            <!doctype html><html><head><meta name="viewport" content="width=device-width, initial-scale=1">
            <style>
              * { box-sizing: border-box; } html,body { margin:0; min-height:100%; color:#f5f5f5; font-family:sans-serif; }
              body { background:transparent; } body.panel { background:#151515; }
              nav { height:72px; display:flex; align-items:center; padding:0 12px; gap:8px; background:#202020; border-bottom:1px solid #3b3b3b; }
              strong { margin-right:8px; font-size:15px; } #content { padding:18px; font-size:16px; color:#b9b9b9; min-height:calc(100vh - 72px); }
              body.map #content { display:none; }
              button { border:1px solid #505050; border-radius:6px; background:#303030; color:#f5f5f5; padding:7px 11px; font-size:13px; }
              button:active { background:#4a4a4a; }
            </style></head><body class="map"><nav><strong>Felrax</strong>
            <button onclick="panel('chat')">Chat</button><button onclick="panel('config')">Config</button>
            <button onclick="panel('settings')">Settings</button><button onclick="panel('map')">Map</button></nav>
            <div id="content"></div>
            <script>function panel(name) { document.body.className = name === 'map' ? 'map' : 'panel'; document.getElementById('content').textContent = name === 'map' ? '' : ('WebView ' + name + ' panel'); window.FelraxHost.selectPanel(name); }</script>
            </body></html>
            """.trimIndent(),
            "text/html",
            "UTF-8",
            null,
        )
    }

    private fun navigationHeight(): Int =
        (72 * resources.displayMetrics.density).toInt()

    private fun setPanel(name: String) {
        runOnUiThread {
            navigationDialog?.window?.setLayout(
                ViewGroup.LayoutParams.MATCH_PARENT,
                if (name == "map") navigationHeight() else ViewGroup.LayoutParams.MATCH_PARENT,
            )
        }
    }

    private inner class HostBridge {
        @JavascriptInterface
        fun selectPanel(name: String) {
            Log.d(TAG, "WebView panel=$name")
            setPanel(name)
        }
    }

    override fun onDestroy() {
        navigationDialog?.dismiss()
        navigationDialog = null
        super.onDestroy()
    }

    private companion object {
        const val TAG = "NativeWebViewDemo"
        const val DEFAULT_SERVER_URL = "http://212.227.39.208:8080"
    }
}

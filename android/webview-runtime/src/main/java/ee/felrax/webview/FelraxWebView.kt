package ee.felrax.webview

import android.annotation.SuppressLint
import android.content.Context
import android.graphics.Color
import android.net.Uri
import android.util.AttributeSet
import android.util.Log
import android.view.Gravity
import android.view.MotionEvent
import android.view.View
import android.webkit.ConsoleMessage
import android.webkit.GeolocationPermissions
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebView
import android.webkit.WebChromeClient
import android.webkit.WebSettings
import android.content.pm.PackageManager
import androidx.core.content.ContextCompat
import android.Manifest
import android.webkit.WebViewClient
import android.widget.FrameLayout
import android.widget.TextView
import androidx.webkit.WebViewAssetLoader
import ee.felrax.runtime.FelraxRuntime
import ee.felrax.runtime.FelraxConfig
import ee.felrax.runtime.FelraxRestTransport
import ee.felrax.runtime.FelraxRuntimeHandle
import ee.felrax.runtime.FelraxGroupProtocol
import ee.felrax.sdk.FelraxBusConnection
import org.json.JSONObject

class FelraxWebView @JvmOverloads constructor(
    context: Context,
    attrs: AttributeSet? = null,
) : FrameLayout(context, attrs), AutoCloseable {
    private val assetLoader = WebViewAssetLoader.Builder()
        .addPathHandler("/assets/", WebViewAssetLoader.AssetsPathHandler(context))
        .build()
    private val statusView = TextView(context).apply {
        setTextColor(Color.WHITE)
        textSize = 16f
        gravity = Gravity.CENTER
        text = "Starting Felrax…"
        setBackgroundColor(Color.rgb(16, 18, 18))
    }
    private var started = false
    private var pageLoaded = false
    private var lastServerUrl: String? = null
    private var lastRuntime: FelraxRuntimeHandle? = null
    private var lastStartRuntime = true
    private var lastGroupProtocol = FelraxGroupProtocol.STATIC_GROUP_KEY
    private val pendingPluginModules = linkedSetOf<String>()
    private var busConnection: FelraxBusConnection? = null
    private var runtimeHandle: FelraxRuntimeHandle? = null

    @SuppressLint("SetJavaScriptEnabled")
    private val webView = WebView(context).apply {
        isFocusable = true
        isFocusableInTouchMode = true
        isClickable = true
        settings.javaScriptEnabled = true
        settings.domStorageEnabled = true
        settings.cacheMode = WebSettings.LOAD_NO_CACHE
        settings.setGeolocationEnabled(true)
        settings.allowFileAccess = false
        settings.allowContentAccess = false
        settings.mediaPlaybackRequiresUserGesture = false
        WebView.setWebContentsDebuggingEnabled(true)
        webChromeClient = object : WebChromeClient() {
            override fun onGeolocationPermissionsShowPrompt(
                origin: String,
                callback: GeolocationPermissions.Callback,
            ) {
                val allowed = ContextCompat.checkSelfPermission(
                    context,
                    Manifest.permission.ACCESS_FINE_LOCATION,
                ) == PackageManager.PERMISSION_GRANTED ||
                    ContextCompat.checkSelfPermission(
                        context,
                        Manifest.permission.ACCESS_COARSE_LOCATION,
                    ) == PackageManager.PERMISSION_GRANTED
                Log.d(LOG_TAG, "WebView geolocation permission origin=$origin allowed=$allowed")
                callback.invoke(origin, allowed, false)
            }

            override fun onConsoleMessage(message: ConsoleMessage): Boolean {
                val text = "${message.message()} (${message.sourceId()}:${message.lineNumber()})"
                when (message.messageLevel()) {
                    ConsoleMessage.MessageLevel.ERROR -> Log.e(LOG_TAG, text)
                    ConsoleMessage.MessageLevel.WARNING -> Log.w(LOG_TAG, text)
                    else -> Log.d(LOG_TAG, text)
                }
                return true
            }
        }
        webViewClient = object : WebViewClient() {
            override fun shouldInterceptRequest(
                view: WebView,
                request: WebResourceRequest,
            ): WebResourceResponse? = assetLoader.shouldInterceptRequest(request.url)

            override fun onPageFinished(view: WebView, url: String) {
                statusView.visibility = View.GONE
                installImeBridge()
                pendingPluginModules.toList().forEach(::injectPluginModule)
                pendingPluginModules.clear()
            }

            override fun onReceivedError(
                view: WebView,
                request: WebResourceRequest,
                error: android.webkit.WebResourceError,
            ) {
                if (request.isForMainFrame) showError("Unable to load Felrax: ${error.description}")
            }

            override fun onRenderProcessGone(
                view: WebView,
                detail: android.webkit.RenderProcessGoneDetail,
            ): Boolean {
                started = false
                pageLoaded = false
                showError("Felrax WebView renderer stopped. Tap to retry.")
                return true
            }
        }
        setOnTouchListener { view, event ->
            if (event.actionMasked == MotionEvent.ACTION_DOWN && !view.hasFocus()) {
                view.requestFocusFromTouch()
            }
            false
        }
    }
    private val nativeBridge = FelraxWebViewBridge(webView, ::showError)

    init {
        webView.addJavascriptInterface(nativeBridge, "FelraxNative")
        webView.addJavascriptInterface(nativeBridge, "FelraxWebViewNative")
        addView(webView, LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.MATCH_PARENT))
        addView(statusView, LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.MATCH_PARENT))
        statusView.setOnClickListener {
            started = false
            start(lastServerUrl, lastRuntime, lastStartRuntime, lastGroupProtocol)
        }
    }

    @JvmOverloads
    fun start(
        serverUrl: String? = null,
        runtime: FelraxRuntimeHandle? = null,
        startRuntime: Boolean = true,
        groupProtocol: FelraxGroupProtocol = FelraxGroupProtocol.STATIC_GROUP_KEY,
    ) {
        if (started) return
        started = true
        val endpoint = serverUrl?.takeIf(String::isNotBlank) ?: DEFAULT_SERVER_URL
        lastServerUrl = endpoint
        lastRuntime = runtime
        lastStartRuntime = startRuntime
        lastGroupProtocol = groupProtocol
        Log.i(
            LOG_TAG,
            when {
                runtime != null -> "Hosted runtime attaching to host-supplied transport"
                !startRuntime -> "Hosted runtime attaching to an out-of-process host runtime"
                else -> "Hosted runtime starting nativeTransport=REST endpoint=$endpoint"
            },
        )
        statusView.text = "Starting Felrax…"
        statusView.visibility = View.VISIBLE
        runtimeHandle = when {
            runtime != null -> runtime
            !startRuntime -> null
            else -> try {
                FelraxRuntime.start(
                    context,
                    FelraxConfig(
                        FelraxRestTransport(
                            endpoint,
                            cacheFile = replayCacheFile(groupProtocol),
                        ),
                        groupProtocol = groupProtocol,
                    ),
                )
            } catch (error: Throwable) {
                started = false
                showError("Unable to start Felrax runtime: ${error.message}")
                return
            }
        }
        busConnection?.close()
        busConnection = ee.felrax.sdk.FelraxBusClient.connect(
            context = context,
            hostPackage = context.packageName,
            busHandle = System.nanoTime(),
            onConnected = { client ->
                nativeBridge.attach(client)
                webView.post {
                    if (!pageLoaded) {
                        pageLoaded = true
                        val page = Uri.parse(ENTRY_URL).buildUpon().apply {
                            appendQueryParameter("hosted", "true")
                        }.build()
                        webView.loadUrl(page.toString())
                    }
                }
            },
            onDisconnected = nativeBridge::detach,
            onError = { error -> showError("Unable to attach Felrax runtime: ${error.message}") },
        )
    }

    private fun showError(message: String) {
        webView.post {
            statusView.text = "$message\n\nTap to retry"
            statusView.visibility = View.VISIBLE
        }
    }

    fun loadJavaScriptPlugin(moduleUrl: String) {
        require(moduleUrl.isNotBlank()) { "JavaScript plugin URL cannot be blank" }
        if (webView.progress < 100) pendingPluginModules += moduleUrl
        else injectPluginModule(moduleUrl)
    }

    fun evaluateJavaScript(source: String, callback: ((String) -> Unit)? = null) {
        webView.post { webView.evaluateJavascript(source) { callback?.invoke(it) } }
    }

    private fun injectPluginModule(moduleUrl: String) {
        val quoted = JSONObject.quote(moduleUrl)
        evaluateJavaScript(
            "(()=>{const run=()=>import($quoted)" +
                ".then(m=>m.default?.(globalThis.felraxRuntime))" +
                ".catch(e=>console.error('Felrax JS plugin failed',e));" +
                "if(globalThis.felraxRuntime)run();else addEventListener(" +
                "'felrax-runtime-ready',run,{once:true});})()",
        )
    }

    private fun installImeBridge() {
        evaluateJavaScript(
            """(()=>{
                if(globalThis.__felraxImeBridgeInstalled)return;
                globalThis.__felraxImeBridgeInstalled=true;
                const bridge=globalThis.FelraxWebViewNative;
                const sync=()=>{
                    const active=document.activeElement;
                    if(active instanceof HTMLInputElement||active instanceof HTMLTextAreaElement){
                        bridge?.showKeyboard?.();
                    }else{
                        bridge?.hideKeyboard?.();
                    }
                };
                document.addEventListener('focusin',sync,true);
                document.addEventListener('focusout',()=>setTimeout(sync,0),true);
            })()""".trimIndent(),
        )
    }

    private fun replayCacheFile(protocol: FelraxGroupProtocol): java.io.File =
        if (protocol == FelraxGroupProtocol.MLS) {
            context.filesDir.resolve("rest-replay.pb")
        } else {
            context.filesDir.resolve("protocols")
                .resolve(protocol.storageNamespace)
                .resolve("rest-replay.pb")
        }

    fun pause() {
        webView.onPause()
    }

    fun resume() {
        webView.onResume()
        if (started && pageLoaded) {
            webView.post { webView.evaluateJavascript("window.dispatchEvent(new Event('pageshow'))", null) }
        }
    }

    override fun close() {
        busConnection?.close()
        busConnection = null
        nativeBridge.close()
        webView.removeJavascriptInterface("FelraxNative")
        webView.removeJavascriptInterface("FelraxWebViewNative")
        webView.destroy()
    }

    companion object {
        const val EXTRA_SERVER_URL = "felrax.serverUrl"
        const val DEFAULT_SERVER_URL = "http://212.227.39.208:8080"
        private const val ENTRY_URL = "https://appassets.androidplatform.net/assets/index.html"
        private const val LOG_TAG = "felrax-webview"
    }
}

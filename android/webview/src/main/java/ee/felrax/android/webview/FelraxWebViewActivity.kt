package ee.felrax.android.webview

import android.annotation.SuppressLint
import android.location.Location
import android.location.LocationListener
import android.location.LocationManager
import android.os.Bundle
import android.os.Looper
import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.appcompat.app.AppCompatActivity
import ee.felrax.android.LocationProvider

class FelraxWebViewActivity : AppCompatActivity(), LocationListener {

    lateinit var bridge: FelraxWebViewBridge
        private set
    private var gpsStarted = false
    private var lm: LocationManager? = null

    @SuppressLint("SetJavaScriptEnabled")
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)

        val wv = WebView(this).apply {
            settings.javaScriptEnabled = true
            settings.domStorageEnabled = true
            settings.allowFileAccess = true
            settings.allowFileAccessFromFileURLs = true
            settings.mediaPlaybackRequiresUserGesture = false
            WebView.setWebContentsDebuggingEnabled(true)
            webViewClient = WebViewClient()
        }

        bridge = FelraxWebViewBridge(wv)
        wv.addJavascriptInterface(bridge, "FelraxNative")
        setContentView(wv)
        wv.loadUrl("file:///android_asset/webview/index.html")
    }

    override fun onResume() {
        super.onResume()
        startGps()
    }

    override fun onPause() {
        stopGps()
        super.onPause()
    }

    private fun startGps() {
        if (gpsStarted) return
        val m = getSystemService(android.content.Context.LOCATION_SERVICE) as? LocationManager ?: return
        lm = m
        try {
            m.requestLocationUpdates(LocationManager.GPS_PROVIDER, 1000L, 0f, this, Looper.getMainLooper())
            gpsStarted = true
        } catch (_: SecurityException) {
            try {
                m.requestLocationUpdates(LocationManager.NETWORK_PROVIDER, 1000L, 0f, this, Looper.getMainLooper())
                gpsStarted = true
            } catch (_: SecurityException) {}
        }
    }

    private fun stopGps() {
        lm?.removeUpdates(this)
        lm = null
        gpsStarted = false
    }

    override fun onLocationChanged(loc: Location) {
        bridge.pushLocation(
            loc.latitude, loc.longitude, loc.accuracy.toDouble(),
            loc.altitude, loc.speed.toDouble(),
            if (loc.hasBearing()) loc.bearing.toDouble() else -1.0,
            loc.time
        )
    }

    override fun onProviderEnabled(p: String) {}
    override fun onProviderDisabled(p: String) {}
    override fun onStatusChanged(p: String?, s: Int, e: Bundle?) {}
}

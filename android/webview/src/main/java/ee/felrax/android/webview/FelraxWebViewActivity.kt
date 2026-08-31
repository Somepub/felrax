package ee.felrax.android.webview

import android.Manifest
import android.content.pm.PackageManager
import android.os.Bundle
import androidx.activity.result.contract.ActivityResultContracts
import androidx.appcompat.app.AppCompatActivity
import androidx.core.content.ContextCompat
import ee.felrax.sdk.FelraxRuntimeHost
import ee.felrax.webview.FelraxWebView

class FelraxWebViewActivity : AppCompatActivity() {
    private lateinit var felraxView: FelraxWebView
    private lateinit var runtimeHost: FelraxRuntimeHost
    private val locationPermission = registerForActivityResult(
        ActivityResultContracts.RequestMultiplePermissions(),
    ) {
        startFelrax()
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        runtimeHost = FelraxRuntimeHost(this)
        felraxView = FelraxWebView(this)
        setContentView(felraxView)
        if (hasLocationPermission()) {
            startFelrax()
        } else {
            locationPermission.launch(
                arrayOf(
                    Manifest.permission.ACCESS_COARSE_LOCATION,
                    Manifest.permission.ACCESS_FINE_LOCATION,
                ),
            )
        }
    }

    private fun startFelrax() {
        val serverUrl = intent.getStringExtra(FelraxWebView.EXTRA_SERVER_URL)
            ?.takeIf(String::isNotBlank)
            ?: FelraxWebView.DEFAULT_SERVER_URL
        runtimeHost.startService(serverUrl = serverUrl)
        felraxView.start(serverUrl = serverUrl, startRuntime = false)
    }

    private fun hasLocationPermission(): Boolean =
        ContextCompat.checkSelfPermission(this, Manifest.permission.ACCESS_FINE_LOCATION) ==
            PackageManager.PERMISSION_GRANTED ||
            ContextCompat.checkSelfPermission(this, Manifest.permission.ACCESS_COARSE_LOCATION) ==
            PackageManager.PERMISSION_GRANTED

    override fun onPause() {
        felraxView.pause()
        super.onPause()
    }

    override fun onResume() {
        super.onResume()
        if (::felraxView.isInitialized) felraxView.resume()
    }

    override fun onDestroy() {
        felraxView.close()
        runtimeHost.close()
        super.onDestroy()
    }
}

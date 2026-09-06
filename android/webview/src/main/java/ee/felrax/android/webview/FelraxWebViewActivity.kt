package ee.felrax.android.webview

import android.Manifest
import android.content.pm.PackageManager
import android.os.Build
import android.os.Binder
import android.os.Bundle
import androidx.activity.result.contract.ActivityResultContracts
import androidx.appcompat.app.AppCompatActivity
import androidx.core.content.ContextCompat
import ee.felrax.sdk.FelraxRuntimeHost
import ee.felrax.webview.FelraxWebView

class FelraxWebViewActivity : AppCompatActivity() {
    private lateinit var felraxView: FelraxWebView
    private lateinit var runtimeHost: FelraxRuntimeHost
    private val uiLeaseToken = Binder()
    private val locationPermission = registerForActivityResult(
        ActivityResultContracts.RequestMultiplePermissions(),
    ) {
        startFelrax()
    }
    private val notificationPermission = registerForActivityResult(
        ActivityResultContracts.RequestPermission(),
    ) {
        startFelraxInternal()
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
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
            ContextCompat.checkSelfPermission(this, Manifest.permission.POST_NOTIFICATIONS) !=
            PackageManager.PERMISSION_GRANTED
        ) {
            notificationPermission.launch(Manifest.permission.POST_NOTIFICATIONS)
            return
        }
        startFelraxInternal()
    }

    private fun startFelraxInternal() {
        val serverUrl = intent.getStringExtra(FelraxWebView.EXTRA_SERVER_URL)
            ?.takeIf(String::isNotBlank)
            ?: FelraxWebView.DEFAULT_SERVER_URL
        runtimeHost.startService(serverUrl = serverUrl, attachUi = false)
        runtimeHost.bind(uiToken = uiLeaseToken)
        felraxView.start(serverUrl = serverUrl, startRuntime = false)
    }

    private fun hasLocationPermission(): Boolean =
        ContextCompat.checkSelfPermission(this, Manifest.permission.ACCESS_FINE_LOCATION) ==
            PackageManager.PERMISSION_GRANTED ||
            ContextCompat.checkSelfPermission(this, Manifest.permission.ACCESS_COARSE_LOCATION) ==
            PackageManager.PERMISSION_GRANTED

    override fun onPause() {
        runtimeHost.setUiVisible(false)
        felraxView.pause()
        super.onPause()
    }

    override fun onResume() {
        super.onResume()
        runtimeHost.setUiVisible(true)
        if (::felraxView.isInitialized) felraxView.resume()
    }

    override fun onDestroy() {
        felraxView.close()
        runtimeHost.close()
        super.onDestroy()
    }
}

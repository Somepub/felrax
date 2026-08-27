package ee.felrax.android.webview

import android.Manifest
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Bundle
import androidx.activity.result.contract.ActivityResultContracts
import androidx.appcompat.app.AppCompatActivity
import androidx.core.content.ContextCompat
import ee.felrax.webview.FelraxWebView

class FelraxWebViewActivity : AppCompatActivity() {
    private lateinit var felraxView: FelraxWebView
    private val locationPermission = registerForActivityResult(
        ActivityResultContracts.RequestMultiplePermissions(),
    ) {
        startFelrax()
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        felraxView = FelraxWebView(this)
        setContentView(felraxView)
        if (ContextCompat.checkSelfPermission(this, Manifest.permission.ACCESS_FINE_LOCATION) ==
            PackageManager.PERMISSION_GRANTED
        ) {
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
        val runtime = Intent(this, FelraxWebViewRuntimeService::class.java).apply {
            putExtra(
                FelraxWebViewRuntimeService.EXTRA_SERVER_URL,
                intent.getStringExtra(FelraxWebView.EXTRA_SERVER_URL),
            )
        }
        ContextCompat.startForegroundService(this, runtime)
        felraxView.start(
            serverUrl = intent.getStringExtra(FelraxWebView.EXTRA_SERVER_URL),
        )
    }

    override fun onDestroy() {
        felraxView.close()
        super.onDestroy()
    }
}

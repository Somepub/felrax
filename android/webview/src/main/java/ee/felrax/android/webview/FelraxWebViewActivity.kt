package ee.felrax.android.webview

import android.Manifest
import android.content.pm.PackageManager
import android.os.Build
import android.os.Binder
import android.os.Bundle
import android.graphics.Color
import android.view.Gravity
import android.view.ViewGroup
import android.widget.Button
import android.widget.LinearLayout
import android.widget.TextView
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
        setContentView(createSampleShell())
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

    private fun createSampleShell(): ViewGroup {
        val root = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setBackgroundColor(Color.rgb(21, 21, 21))
        }
        val navigation = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setPadding(12, 8, 12, 8)
            setBackgroundColor(Color.rgb(32, 32, 32))
        }
        val title = TextView(this).apply {
            text = "Felrax WebView"
            setTextColor(Color.WHITE)
            textSize = 16f
            setPadding(0, 0, 12, 0)
        }
        navigation.addView(title, LinearLayout.LayoutParams(0, 48, 1f))
        listOf("Chat", "Config", "Settings", "Map").forEach { panel ->
            val button = Button(this).apply {
                text = panel
                textSize = 12f
                isAllCaps = false
                setOnClickListener {
                    felraxView.evaluateJavaScript(
                        "window.dispatchEvent(new CustomEvent('felrax-host-panel', {detail: ${org.json.JSONObject.quote(panel.lowercase())}}));",
                        null,
                    )
                }
            }
            navigation.addView(
                button,
                LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.WRAP_CONTENT,
                    48,
                ),
            )
        }
        root.addView(
            navigation,
            LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT,
            ),
        )
        root.addView(
            felraxView,
            LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                0,
                1f,
            ),
        )
        return root
    }

    override fun onStart() {
        super.onStart()
        runtimeHost.setUiVisible(true)
    }

    override fun onPause() {
        felraxView.pause()
        super.onPause()
    }

    override fun onResume() {
        super.onResume()
        runtimeHost.setUiVisible(true)
        if (::felraxView.isInitialized) felraxView.resume()
    }

    override fun onStop() {
        runtimeHost.setUiVisible(false)
        super.onStop()
    }

    override fun onDestroy() {
        felraxView.close()
        runtimeHost.close()
        super.onDestroy()
    }
}

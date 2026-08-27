package ee.felrax.android.webview

import android.os.Bundle
import androidx.appcompat.app.AppCompatActivity
import ee.felrax.webview.FelraxWebView

class FelraxWebViewActivity : AppCompatActivity() {
    private lateinit var felraxView: FelraxWebView

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        felraxView = FelraxWebView(this)
        setContentView(felraxView)
        felraxView.start(intent.getStringExtra(FelraxWebView.EXTRA_SERVER_URL))
    }

    override fun onDestroy() {
        felraxView.close()
        super.onDestroy()
    }
}

package ee.felrax.android

import android.app.Activity
import android.content.ComponentName
import android.content.Intent
import android.os.Bundle

class LauncherActivity : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)

        startForegroundService(Intent(this, FelraxLocationService::class.java))

        val i = Intent(Intent.ACTION_MAIN).apply {
            component = ComponentName("ee.felrax.android", "android.app.NativeActivity")
            addFlags(Intent.FLAG_ACTIVITY_CLEAR_TOP or Intent.FLAG_ACTIVITY_SINGLE_TOP)
        }
        startActivity(i)

        finish()
    }
}

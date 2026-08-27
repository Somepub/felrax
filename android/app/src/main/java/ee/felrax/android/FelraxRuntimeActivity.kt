package ee.felrax.android

import android.app.NativeActivity
import android.content.ComponentName
import android.content.pm.PackageManager
import android.os.Bundle

/** Native runtime owner used by the WebView target; it never presents egui. */
class FelraxRuntimeActivity : NativeActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        packageManager.setComponentEnabledSetting(
            ComponentName(this, ee.felrax.android.ipc.FelraxBusService::class.java),
            PackageManager.COMPONENT_ENABLED_STATE_ENABLED,
            PackageManager.DONT_KILL_APP,
        )
        super.onCreate(savedInstanceState)
    }

    fun isHeadlessRuntime(): Boolean = true
}

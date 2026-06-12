package ee.felrax.android

import android.app.Activity
import android.app.Application
import android.content.Intent
import android.net.Uri
import android.os.Bundle
import android.os.PowerManager
import android.os.Process
import android.provider.Settings
import android.util.Log

class FelraxApp : Application() {

    override fun onCreate() {
        super.onCreate()
        try {
            System.loadLibrary("felrax_android")
        } catch (t: Throwable) {}

        // Pre-load HardwareDecoder class (called from Rust/JNI, needs to be in DEX)
        try {
            Class.forName("ee.felrax.android.HardwareDecoder")
            CameraIrohSender.storeDecoderClass(ee.felrax.android.HardwareDecoder::class.java)
        } catch (_: Exception) {}

        // Request battery optimization exemption — critical for long streaming sessions
        requestBatteryExemption()

        registerActivityLifecycleCallbacks(object : ActivityLifecycleCallbacks {
            override fun onActivityCreated(activity: Activity, b: Bundle?) {
                if (activity is android.app.NativeActivity) {
                    try {
                        startForegroundService(
                            Intent(this@FelraxApp, FelraxLocationService::class.java)
                        )
                    } catch (t: Throwable) {
                        Log.w("FelraxApp", "startForegroundService failed: ${t.message}")
                    }
                }
            }
            override fun onActivityPreDestroyed(activity: Activity) {
                if (activity is android.app.NativeActivity) {
                    // Kill before onDestroy — android_activity crate deadlocks there
                    Process.killProcess(Process.myPid())
                }
            }
            override fun onActivityStarted(a: Activity) {}
            override fun onActivityResumed(a: Activity) {}
            override fun onActivityPaused(a: Activity) {}
            override fun onActivityStopped(a: Activity) {}
            override fun onActivityDestroyed(a: Activity) {}
            override fun onActivitySaveInstanceState(a: Activity, b: Bundle) {}
        })
    }

    private fun requestBatteryExemption() {
        try {
            val pm = getSystemService(POWER_SERVICE) as PowerManager
            val packageName = packageName
            if (!pm.isIgnoringBatteryOptimizations(packageName)) {
                val intent = Intent(Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS).apply {
                    data = Uri.parse("package:$packageName")
                    addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                }
                startActivity(intent)
                Log.i("FelraxApp", "Requesting battery optimization exemption")
            } else {
                Log.i("FelraxApp", "Already exempt from battery optimization")
            }
        } catch (t: Throwable) {
            Log.w("FelraxApp", "Battery exemption request failed: ${t.message}")
        }
    }
}

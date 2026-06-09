package ee.felrax.android

import android.app.Activity
import android.app.Application
import android.content.Intent
import android.os.Bundle
import android.os.Process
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
}

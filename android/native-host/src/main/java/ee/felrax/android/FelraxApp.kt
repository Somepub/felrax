package ee.felrax.android

import android.app.ActivityManager
import android.app.Application
import android.content.Context
import android.os.Build
import android.util.Log

class FelraxApp : Application() {
    override fun onCreate() {
        super.onCreate()
        if (processName() != packageName) {
            return
        }

        try {
            System.loadLibrary("felrax_android")
        } catch (error: Throwable) {
            Log.e(TAG, "Unable to load the Felrax native runtime", error)
            return
        }

        try {
            Class.forName("ee.felrax.android.HardwareDecoder")
            CameraSender.storeDecoderClass(HardwareDecoder::class.java)
        } catch (error: Exception) {
            Log.w(TAG, "Hardware decoder initialization failed", error)
        }
    }

    private fun processName(): String? {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            return getProcessName()
        }
        val manager = getSystemService(Context.ACTIVITY_SERVICE) as ActivityManager
        return manager.runningAppProcesses
            ?.firstOrNull { it.pid == android.os.Process.myPid() }
            ?.processName
    }

    private companion object {
        const val TAG = "felrax_app"
    }
}

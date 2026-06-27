package ee.felrax.android

import android.app.Application
import android.content.Intent
import android.net.Uri
import android.os.PowerManager
import android.provider.Settings
import android.util.Log

class FelraxApp : Application() {

    override fun onCreate() {
        super.onCreate()
        try {
            System.loadLibrary("felrax_android")
        } catch (t: Throwable) {}

        try {
            Class.forName("ee.felrax.android.HardwareDecoder")
            CameraSender.storeDecoderClass(HardwareDecoder::class.java)
        } catch (_: Exception) {}

        requestBatteryExemption()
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

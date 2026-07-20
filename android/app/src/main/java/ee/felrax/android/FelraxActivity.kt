package ee.felrax.android

import android.Manifest
import android.app.NativeActivity
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.PowerManager
import android.provider.Settings
import android.util.Log
import androidx.core.content.ContextCompat

class FelraxActivity : NativeActivity() {
    private companion object {
        const val REQ_LOCATION = 1001
        const val REQ_NOTIFICATIONS = 1002
    }

    private var notificationPermissionRequested = false
    private var batteryExemptionRequested = false

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        ensureLocationService()
    }

    override fun onResume() {
        super.onResume()
        ensureLocationService()
    }

    private fun ensureLocationService() {
        if (
            Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
            ContextCompat.checkSelfPermission(
                this,
                Manifest.permission.POST_NOTIFICATIONS,
            ) != PackageManager.PERMISSION_GRANTED &&
            !notificationPermissionRequested
        ) {
            notificationPermissionRequested = true
            requestPermissions(
                arrayOf(Manifest.permission.POST_NOTIFICATIONS),
                REQ_NOTIFICATIONS,
            )
            return
        }

        ensureLocationPermissionAndStartService()
    }

    private fun ensureLocationPermissionAndStartService() {
        val hasFine =
            ContextCompat.checkSelfPermission(
                this,
                Manifest.permission.ACCESS_FINE_LOCATION,
            ) == PackageManager.PERMISSION_GRANTED

        val hasCoarse =
            ContextCompat.checkSelfPermission(
                this,
                Manifest.permission.ACCESS_COARSE_LOCATION,
            ) == PackageManager.PERMISSION_GRANTED

        if (hasFine || hasCoarse) {
            startFelraxService()
            return
        }

        requestPermissions(
            arrayOf(
                Manifest.permission.ACCESS_FINE_LOCATION,
                Manifest.permission.ACCESS_COARSE_LOCATION,
            ),
            REQ_LOCATION,
        )
    }

    override fun onRequestPermissionsResult(
        requestCode: Int,
        permissions: Array<out String>,
        grantResults: IntArray,
    ) {
        super.onRequestPermissionsResult(requestCode, permissions, grantResults)

        when (requestCode) {
            REQ_NOTIFICATIONS -> {
                ensureLocationPermissionAndStartService()
            }

            REQ_LOCATION -> {
                val granted = grantResults.any { it == PackageManager.PERMISSION_GRANTED }
                if (granted) {
                    startFelraxService()
                }
            }
        }
    }

    private fun startFelraxService() {
        try {
            ContextCompat.startForegroundService(
                this,
                Intent(this, FelraxLocationService::class.java),
            )
            requestBatteryExemptionOnce()
        } catch (t: Throwable) {
            Log.e("FelraxActivity", "Unable to start location service", t)
        }
    }

    private fun requestBatteryExemptionOnce() {
        if (batteryExemptionRequested) {
            return
        }
        batteryExemptionRequested = true

        try {
            val powerManager = getSystemService(POWER_SERVICE) as PowerManager
            if (!powerManager.isIgnoringBatteryOptimizations(packageName)) {
                startActivity(
                    Intent(Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS).apply {
                        data = Uri.parse("package:$packageName")
                    },
                )
                Log.i("FelraxActivity", "Requesting battery optimization exemption")
            }
        } catch (t: Throwable) {
            Log.w("FelraxActivity", "Battery exemption request failed: ${t.message}")
        }
    }
}

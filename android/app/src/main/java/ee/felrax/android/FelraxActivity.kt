package ee.felrax.android

import android.Manifest
import android.app.NativeActivity
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Bundle
import androidx.core.content.ContextCompat

class FelraxActivity : NativeActivity() {
    private companion object {
        const val REQ_LOCATION = 1001
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        ensureLocationService()
    }

    override fun onResume() {
        super.onResume()
        ensureLocationService()
    }

    private fun ensureLocationService() {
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

        if (requestCode != REQ_LOCATION) {
            return
        }

        val granted = grantResults.any { it == PackageManager.PERMISSION_GRANTED }

        if (granted) {
            startFelraxService()
        }
    }

    private fun startFelraxService() {
        ContextCompat.startForegroundService(
            this,
            Intent(this, FelraxLocationService::class.java),
        )
    }
}
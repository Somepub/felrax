package ee.felrax.android

import android.Manifest
import android.app.NativeActivity
import android.content.Intent
import android.content.pm.PackageManager
import androidx.core.content.ContextCompat

class FelraxActivity : NativeActivity() {
    override fun onResume() {
        super.onResume()

        val hasLocation =
            ContextCompat.checkSelfPermission(this, Manifest.permission.ACCESS_FINE_LOCATION) == PackageManager.PERMISSION_GRANTED ||
                    ContextCompat.checkSelfPermission(this, Manifest.permission.ACCESS_COARSE_LOCATION) == PackageManager.PERMISSION_GRANTED

        if (hasLocation) {
            ContextCompat.startForegroundService(
                this,
                Intent(this, FelraxLocationService::class.java)
            )
        }
    }
}
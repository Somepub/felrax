package ee.felrax.android

import android.app.Activity
import android.content.pm.PackageManager
import android.os.Bundle
import android.util.Log
import androidx.core.app.ActivityCompat
import androidx.core.content.ContextCompat

class CameraPermissionActivity : Activity() {

    companion object {
        private const val TAG = "felrax-camperm"
        private const val REQUEST_CODE = 1001
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)

        if (ContextCompat.checkSelfPermission(this, android.Manifest.permission.CAMERA)
            == PackageManager.PERMISSION_GRANTED
        ) {
            startRequestedStream()
            finish()
            return
        }

        ActivityCompat.requestPermissions(
            this,
            arrayOf(android.Manifest.permission.CAMERA),
            REQUEST_CODE
        )
    }

    override fun onRequestPermissionsResult(
        requestCode: Int,
        permissions: Array<out String>,
        grantResults: IntArray
    ) {
        super.onRequestPermissionsResult(requestCode, permissions, grantResults)

        if (requestCode == REQUEST_CODE) {
            if (grantResults.isNotEmpty() && grantResults[0] == PackageManager.PERMISSION_GRANTED) {
                Log.i(TAG, "CAMERA permission granted")
                startRequestedStream()
            } else {
                Log.w(TAG, "CAMERA permission denied")
            }
        }
        finish()
    }

    private fun startRequestedStream() {
        val mode = intent.getStringExtra(CameraStreamingService.EXTRA_MODE)
            ?.let { runCatching { StreamMode.valueOf(it) }.getOrNull() }
        if (mode == null) {
            Log.e(TAG, "Camera permission activity received an invalid stream mode")
            return
        }
        CameraCapture.startService(
            this,
            mode,
            intent.getStringExtra(CameraStreamingService.EXTRA_UID).orEmpty(),
            intent.getStringExtra(CameraStreamingService.EXTRA_MULTICAST_GROUP).orEmpty(),
            intent.getIntExtra(CameraStreamingService.EXTRA_PORT, 5004),
        )
    }
}

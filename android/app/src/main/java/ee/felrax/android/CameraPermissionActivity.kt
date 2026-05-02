package ee.felrax.android

import android.app.Activity
import android.content.pm.PackageManager
import android.os.Bundle
import android.util.Log
import androidx.core.app.ActivityCompat
import androidx.core.content.ContextCompat

/**
 * Transparent trampoline Activity whose only job is to request the CAMERA
 * permission and then finish.  NativeActivity cannot reliably show the system
 * permission dialog itself (the dialog sometimes appears behind the GL surface
 * or the request is silently dropped when called from a non-main thread).
 *
 * Usage: start this Activity with FLAG_ACTIVITY_NEW_TASK; once the user
 * responds the caller should re-try CameraCapture.start() — the permission
 * will now be granted.
 */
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
            // Already granted — nothing to do
            Log.d(TAG, "CAMERA already granted, finishing")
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
            } else {
                Log.w(TAG, "CAMERA permission denied")
            }
        }
        finish()
    }
}

package ee.felrax.android

import android.annotation.SuppressLint
import android.app.Activity
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.util.Log
import androidx.core.app.ActivityCompat
import androidx.core.content.ContextCompat

/**
 * Entry point for starting/stopping camera streaming.
 * Camera2 capture and encoding is now handled entirely by CameraWebRtcSender
 * (WebRTC SDK with hardware H.264 encoder) which streams directly to MediaMTX.
 */
object CameraCapture {
    private const val TAG = "felrax-camera"

    @JvmStatic
    fun start(context: Context, host: String, port: Int, uid: String) {
        if (ContextCompat.checkSelfPermission(context, android.Manifest.permission.CAMERA)
            != PackageManager.PERMISSION_GRANTED
        ) {
            Log.w(TAG, "CAMERA permission not yet granted, requesting via helper…")
            val intent = Intent(context, CameraPermissionActivity::class.java)
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            context.startActivity(intent)
            return
        }

        Log.i(TAG, "Starting WebRTC stream → $host:$port/$uid")
        CameraWebRtcSender.start(context, host, port, uid)
    }

    @JvmStatic
    fun stop() {
        CameraWebRtcSender.stop()
        Log.i(TAG, "Camera stopped")
    }
}

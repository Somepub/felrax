package ee.felrax.android

import android.annotation.SuppressLint
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.util.Log
import androidx.core.content.ContextCompat
import androidx.core.net.toUri

object CameraCapture {
    private const val TAG = "felrax-camera"

    @JvmStatic
    external fun sendWebRtcSignal(
        signalType: Int,
        fromUid: String,
        toUid: String,
        payload: String,
    )

    @JvmStatic
    fun start(context: Context, mode: String, host: String, port: Int, uid: String) {
        val streamMode = when (mode) {
            "RTP_UDP" -> StreamMode.RTP_UDP
            "IROH" -> StreamMode.IROH
            else -> { Log.e(TAG, "Unknown mode: $mode"); return }
        }
        start(context, streamMode, uid)
    }

    @SuppressLint("BatteryLife")
    fun start(context: Context, mode: StreamMode, uid: String) {
        if (ContextCompat.checkSelfPermission(context, android.Manifest.permission.CAMERA)
            != PackageManager.PERMISSION_GRANTED
        ) {
            Log.w(TAG, "Camera permission not granted, requesting…")
            context.startActivity(
                Intent(context, CameraPermissionActivity::class.java)
                    .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            )
            return
        }

        try {
            val pm = context.getSystemService(Context.POWER_SERVICE) as android.os.PowerManager
            if (!pm.isIgnoringBatteryOptimizations(context.packageName)) {
                val intent = Intent(android.provider.Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS).apply {
                    data = "package:${context.packageName}".toUri()
                    addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                }
                context.startActivity(intent)
                Log.i(TAG, "Requesting battery exemption before streaming")
            }
        } catch (_: Exception) {}

        when (mode) {
            StreamMode.RTP_UDP -> {
                Log.i(TAG, "Starting RTP/UDP stream (multicast)")
                CameraSender.start(context, CameraSender.Mode.RTP_UDP, uid)
            }
            StreamMode.IROH -> {
                Log.i(TAG, "Starting IROH/QUIC stream")
                CameraSender.start(context, CameraSender.Mode.IROH, uid)
            }
        }
    }

    @JvmStatic
    fun stop() {
        if (CameraSender.running) CameraSender.stop()
    }
}

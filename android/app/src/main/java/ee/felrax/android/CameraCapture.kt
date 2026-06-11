package ee.felrax.android

import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.util.Log
import androidx.core.content.ContextCompat

object CameraCapture {
    private const val TAG = "felrax-camera"

    // JNI: Java_ee_felrax_android_CameraCapture_sendWebRtcSignal in android.rs
    @JvmStatic
    external fun sendWebRtcSignal(
        signalType: Int,
        fromUid: String,
        toUid: String,
        payload: String,
    )

    @JvmStatic
    fun start(context: Context, mode: String, host: String, port: Int, uid: String) {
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

        when (mode) {
            "RTP_UDP" -> {
                Log.i(TAG, "Starting RTP/UDP stream (multicast)")
                CameraRtpSender.start(context)
            }
            "IROH" -> {
                Log.i(TAG, "Starting IROH/QUIC stream")
                CameraIrohSender.start(context, uid)
            }
            else -> Log.e(TAG, "Unknown mode: $mode")
        }
    }

    @JvmStatic
    fun stop(mode: String) {
        when (mode) {
            "RTP_UDP" -> CameraRtpSender.stop()
            "IROH"    -> CameraIrohSender.stop()
        }
    }

    @JvmStatic
    fun openViewer(context: Context,
                   multicastGroup: String = CameraRtpSender.MULTICAST_GROUP,
                   rtpPort: Int = CameraRtpSender.RTP_PORT) {
        VideoViewActivity.startRtp(context, multicastGroup, rtpPort)
    }

    @JvmStatic
    fun openWebRtcBrowser(context: Context, url: String) {
        VideoViewActivity.startWebRtcBrowser(context, url)
    }
}

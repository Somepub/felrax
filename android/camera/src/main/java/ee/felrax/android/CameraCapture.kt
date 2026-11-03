package ee.felrax.android

import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.util.Log
import androidx.core.content.ContextCompat
import com.google.mlkit.vision.barcode.common.Barcode
import com.google.mlkit.vision.codescanner.GmsBarcodeScannerOptions
import com.google.mlkit.vision.codescanner.GmsBarcodeScanning

object CameraCapture {
    private const val TAG = "felrax-camera"
    @Volatile private var appContext: Context? = null

    @JvmStatic
    external fun sendCameraSignal(
        signalType: Int,
        fromUid: String,
        toUid: String,
        payload: String,
    )

    @JvmStatic
    fun start(context: Context, mode: String, multicastGroup: String, port: Int, uid: String) {
        val streamMode = when (mode) {
            "RTP_UDP" -> StreamMode.RTP_UDP
            "IROH" -> StreamMode.IROH
            else -> { Log.e(TAG, "Unknown mode: $mode"); return }
        }
        start(context, streamMode, uid, multicastGroup, port)
    }

    fun start(context: Context, mode: StreamMode, uid: String, multicastGroup: String, port: Int) {
        appContext = context.applicationContext
        if (ContextCompat.checkSelfPermission(context, android.Manifest.permission.CAMERA)
            != PackageManager.PERMISSION_GRANTED
        ) {
            Log.w(TAG, "Camera permission not granted, requesting…")
            context.startActivity(
                Intent(context, CameraPermissionActivity::class.java)
                    .putExtra(CameraStreamingService.EXTRA_MODE, mode.name)
                    .putExtra(CameraStreamingService.EXTRA_UID, uid)
                    .putExtra(CameraStreamingService.EXTRA_MULTICAST_GROUP, multicastGroup)
                    .putExtra(CameraStreamingService.EXTRA_PORT, port)
                    .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            )
            return
        }
        startService(context, mode, uid, multicastGroup, port)
    }

    internal fun startService(
        context: Context,
        mode: StreamMode,
        uid: String,
        multicastGroup: String,
        port: Int,
    ) {
        val intent = Intent(context, CameraStreamingService::class.java)
            .setAction(CameraStreamingService.ACTION_START)
            .putExtra(CameraStreamingService.EXTRA_MODE, mode.name)
            .putExtra(CameraStreamingService.EXTRA_UID, uid)
            .putExtra(CameraStreamingService.EXTRA_MULTICAST_GROUP, multicastGroup)
            .putExtra(CameraStreamingService.EXTRA_PORT, port)
        try {
            ContextCompat.startForegroundService(context, intent)
        } catch (error: SecurityException) {
            Log.e(TAG, "Camera foreground service could not start", error)
        } catch (error: IllegalStateException) {
            Log.e(TAG, "Camera foreground service start is not allowed in the current app state", error)
        }
    }

    @JvmStatic
    fun stop() {
        val context = appContext
        if (context != null) {
            context.startService(
                Intent(context, CameraStreamingService::class.java)
                    .setAction(CameraStreamingService.ACTION_STOP)
            )
        } else if (CameraSender.running) {
            CameraSender.stop()
        }
    }

    @JvmStatic
    fun hasQrCamera(context: Context): Boolean =
        context.packageManager.hasSystemFeature(PackageManager.FEATURE_CAMERA_ANY)

    @JvmStatic
    fun startQrScan(context: Context, onResult: (String) -> Unit) {
        if (!hasQrCamera(context)) {
            onResult("error:No camera is available on this device.")
            return
        }
        if (ContextCompat.checkSelfPermission(context, android.Manifest.permission.CAMERA)
            != PackageManager.PERMISSION_GRANTED
        ) {
            Log.w(TAG, "QR scan skipped; CAMERA permission is not granted")
            onResult("error:Camera permission is not granted.")
            return
        }
        val options = GmsBarcodeScannerOptions.Builder()
            .setBarcodeFormats(Barcode.FORMAT_QR_CODE)
            .enableAutoZoom()
            .build()
        GmsBarcodeScanning.getClient(context, options)
            .startScan()
            .addOnSuccessListener { barcode ->
                onResult(barcode.rawValue ?: "error:The scanned QR code did not contain Felrax data.")
            }
            .addOnCanceledListener { onResult("error:QR scanning was cancelled.") }
            .addOnFailureListener { error ->
                onResult("error:${error.message ?: "QR scanning failed."}")
            }
    }
}

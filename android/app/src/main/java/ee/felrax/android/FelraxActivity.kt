package ee.felrax.android

import android.Manifest
import android.app.NativeActivity
import android.content.ComponentName
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.PowerManager
import android.os.Process
import android.provider.Settings
import android.util.Log
import androidx.core.content.ContextCompat
import com.google.mlkit.vision.barcode.common.Barcode
import com.google.mlkit.vision.codescanner.GmsBarcodeScannerOptions
import com.google.mlkit.vision.codescanner.GmsBarcodeScanning

class FelraxActivity : NativeActivity() {
    private companion object {
        const val REQ_LOCATION = 1001
        const val REQ_NOTIFICATIONS = 1002
        const val REQ_OPEN_ENCFX = 1003
        const val REQ_SAVE_ENCFX = 1004
    }

    private var notificationPermissionRequested = false
    private var batteryExemptionRequested = false
    @Volatile private var qrScanResult: String? = null
    @Volatile private var encfxImportResult: String? = null
    @Volatile private var encfxExportResult: String? = null
    private var pendingEncfxContents: String? = null

    override fun onCreate(savedInstanceState: Bundle?) {
        // Explicit Exit disables the exported bus so an external plugin cannot
        // immediately resurrect this process. Launching the UI opts back in.
        packageManager.setComponentEnabledSetting(
            ComponentName(this, ee.felrax.android.ipc.FelraxBusService::class.java),
            PackageManager.COMPONENT_ENABLED_STATE_ENABLED,
            PackageManager.DONT_KILL_APP,
        )
        super.onCreate(savedInstanceState)
        startTaskWatchdog()
        ensureLocationService()
    }

    override fun onResume() {
        super.onResume()
        ensureLocationService()
    }

    fun hasQrCamera(): Boolean =
        packageManager.hasSystemFeature(PackageManager.FEATURE_CAMERA_ANY)

    fun startQrScan() {
        runOnUiThread {
            if (!hasQrCamera()) {
                qrScanResult = "error:No camera is available on this device."
                return@runOnUiThread
            }
            val options = GmsBarcodeScannerOptions.Builder()
                .setBarcodeFormats(Barcode.FORMAT_QR_CODE)
                .enableAutoZoom()
                .build()
            GmsBarcodeScanning.getClient(this, options)
                .startScan()
                .addOnSuccessListener { barcode ->
                    qrScanResult = barcode.rawValue
                        ?: "error:The scanned QR code did not contain Felrax data."
                }
                .addOnCanceledListener {
                    qrScanResult = "error:QR scanning was cancelled."
                }
                .addOnFailureListener { error ->
                    qrScanResult = "error:${error.message ?: "QR scanning failed."}"
                }
        }
    }

    @Synchronized
    fun pollQrScanResult(): String? =
        qrScanResult.also { qrScanResult = null }

    fun openEncfxFile() {
        runOnUiThread {
            startActivityForResult(
                Intent(Intent.ACTION_OPEN_DOCUMENT).apply {
                    addCategory(Intent.CATEGORY_OPENABLE)
                    type = "application/octet-stream"
                    putExtra(Intent.EXTRA_MIME_TYPES, arrayOf("application/octet-stream", "application/json", "text/plain"))
                },
                REQ_OPEN_ENCFX,
            )
        }
    }

    @Synchronized
    fun pollEncfxImportResult(): String? =
        encfxImportResult.also { encfxImportResult = null }

    fun saveEncfxFile(name: String, contents: String) {
        pendingEncfxContents = contents
        runOnUiThread {
            startActivityForResult(
                Intent(Intent.ACTION_CREATE_DOCUMENT).apply {
                    addCategory(Intent.CATEGORY_OPENABLE)
                    type = "application/octet-stream"
                    putExtra(Intent.EXTRA_TITLE, name)
                },
                REQ_SAVE_ENCFX,
            )
        }
    }

    @Synchronized
    fun pollEncfxExportResult(): String? =
        encfxExportResult.also { encfxExportResult = null }

    @Deprecated("NativeActivity requires the legacy activity-result callback")
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        super.onActivityResult(requestCode, resultCode, data)
        when (requestCode) {
            REQ_OPEN_ENCFX -> {
                if (resultCode != RESULT_OK || data?.data == null) {
                    encfxImportResult = "error:File selection was cancelled."
                    return
                }
                encfxImportResult = try {
                    contentResolver.openInputStream(data.data!!)?.bufferedReader()?.use { it.readText() }
                        ?: "error:Unable to read the selected .encfx file."
                } catch (error: Throwable) {
                    "error:${error.message ?: "Unable to read the selected .encfx file."}"
                }
            }
            REQ_SAVE_ENCFX -> {
                val contents = pendingEncfxContents
                pendingEncfxContents = null
                if (resultCode != RESULT_OK || data?.data == null || contents == null) {
                    encfxExportResult = "error:File export was cancelled."
                    return
                }
                encfxExportResult = try {
                    contentResolver.openOutputStream(data.data!!)?.bufferedWriter()?.use {
                        it.write(contents)
                    }
                    "saved"
                } catch (error: Throwable) {
                    "error:${error.message ?: "Unable to export the .encfx file."}"
                }
            }
        }
    }

    private fun startTaskWatchdog() {
        try {
            startService(
                Intent(this, FelraxTaskWatchService::class.java).putExtra(
                    FelraxTaskWatchService.EXTRA_MAIN_PID,
                    Process.myPid(),
                ),
            )
        } catch (t: Throwable) {
            Log.w("FelraxActivity", "Unable to start task watchdog: ${t.message}", t)
        }
    }

    @Deprecated("Android's legacy back callback is required by NativeActivity")
    override fun onBackPressed() {
        // Keep the single native winit event loop alive. Finishing a
        // NativeActivity while the foreground service retains this process
        // makes the next launch fail with WinitEventLoop(RecreationAttempt).
        moveTaskToBack(true)
    }

    override fun onDestroy() {
        val mustResetNativeProcess = !isChangingConfigurations
        super.onDestroy()

        if (mustResetNativeProcess) {
            Log.i(
                "FelraxActivity",
                "NativeActivity destroyed; resetting process for a clean next launch",
            )
            Process.killProcess(Process.myPid())
        }
    }

    /** Called by Rust when winit has already owned an event loop in this process. */
    fun recoverNativeRecreation() {
        Log.w("FelraxActivity", "Stale native process detected; relaunching cleanly")
        startActivity(
            Intent(this, FelraxRestartActivity::class.java).addFlags(
                Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TASK,
            ),
        )

        Thread {
            Thread.sleep(150L)
            Process.killProcess(Process.myPid())
        }.start()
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

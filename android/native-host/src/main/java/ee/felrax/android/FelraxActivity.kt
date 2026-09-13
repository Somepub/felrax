package ee.felrax.android

import android.Manifest
import android.app.NativeActivity
import android.content.ComponentName
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Rect
import android.content.res.Configuration
import android.net.Uri
import android.os.Build
import android.os.Binder
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.os.PowerManager
import android.os.Process
import android.provider.Settings
import android.util.Log
import android.view.WindowInsets
import android.provider.OpenableColumns
import androidx.documentfile.provider.DocumentFile
import androidx.core.content.ContextCompat
import ee.felrax.runtime.FelraxConfig
import ee.felrax.runtime.FelraxGroupProtocol
import ee.felrax.runtime.FelraxRestTransport
import ee.felrax.runtime.FelraxRuntime
import ee.felrax.runtime.FelraxRuntimeHandle
import ee.felrax.runtime.FelraxTransport
import ee.felrax.sdk.FelraxRuntimeHost
import java.util.concurrent.atomic.AtomicBoolean

open class FelraxActivity : NativeActivity() {
    private companion object {
        const val TAG = "FelraxActivity"
        const val REQ_LOCATION = 1001
        const val REQ_NOTIFICATIONS = 1002
        const val REQ_OPEN_ENCFX = 1003
        const val REQ_SAVE_ENCFX = 1004
        const val REQ_OPEN_LOCAL_TILE = 1005
        const val REQ_OPEN_XYZ_DIRECTORY = 1006
        const val REQ_OPEN_TAK_FILE = 1007
        const val STARTUP_TIMEOUT_MS = 15_000L
        val REDRAW_DELAYS_MS = longArrayOf(0L, 50L, 200L, 500L)
        val NATIVE_ACTIVITY_STARTED = AtomicBoolean(false)
    }

    private val redrawHandler = Handler(Looper.getMainLooper())
    private val redrawRunnable = Runnable { requestFelraxRedrawNow() }
    private val startupWatchdog = Runnable {
        if (activityResumed && !nativeUiReady) {
            Log.e(TAG, "Native UI startup timed out while visible")
            recoverNativeRecreation()
        }
    }
    @Volatile private var nativeUiReady = false
    @Volatile private var activityResumed = false
    @Volatile private var nativeRecoveryStarted = false
    private var locationServiceStartRequested = false
    private val uiLeaseToken = Binder()
    private lateinit var runtimeHost: FelraxRuntimeHost
    private var embeddedRuntime: FelraxRuntimeHandle? = null

    private var notificationPermissionRequested = false
    private var batteryExemptionRequested = false
    @Volatile private var qrScanResult: String? = null
    @Volatile private var encfxImportResult: String? = null
    @Volatile private var encfxExportResult: String? = null
    @Volatile private var takFileSelectionResult: String? = null
    private var pendingEncfxContents: String? = null
    private var pendingLocalTileExtensions: Set<String> = emptySet()
    @Volatile private var localTileSelectionResult: String? = null

    override fun onCreate(savedInstanceState: Bundle?) {
        Log.i(TAG, "onCreate pid=${Process.myPid()} restored=${savedInstanceState != null}")
        if (!NATIVE_ACTIVITY_STARTED.compareAndSet(false, true)) {
            Log.w(TAG, "Native activity recreated in retained process; requesting clean relaunch")
            FelraxUiLifecycle.markStopping(this)
            sendBroadcast(
                Intent(this, FelraxRecoveryReceiver::class.java)
                    .setAction(FelraxRecoveryReceiver.ACTION_RECOVER_NATIVE_UI)
                    .putExtra(FelraxRecoveryReceiver.EXTRA_STALE_PID, Process.myPid()),
            )
            return
        }
        FelraxUiLifecycle.markStarting(this)
        packageManager.setComponentEnabledSetting(
            ComponentName(this, ee.felrax.runtime.ipc.FelraxBusService::class.java),
            PackageManager.COMPONENT_ENABLED_STATE_ENABLED,
            PackageManager.DONT_KILL_APP,
        )
        super.onCreate(savedInstanceState)
        runtimeHost = FelraxRuntimeHost(this)
        ensureLocationService()
        attachRuntimeLease()
    }

    override fun onStart() {
        super.onStart()
        Log.d(TAG, "onStart")
    }

    override fun onResume() {
        super.onResume()
        activityResumed = true
        runtimeHost.setUiVisible(true)
        setNativeRenderingActiveSafe(true)
        Log.d(TAG, "onResume")
        ensureLocationService()
        scheduleFelraxRedraws()
        if (!nativeUiReady) {
            redrawHandler.removeCallbacks(startupWatchdog)
            redrawHandler.postDelayed(startupWatchdog, STARTUP_TIMEOUT_MS)
        }
    }

    override fun onPause() {
        activityResumed = false
        runtimeHost.setUiVisible(false)
        setNativeRenderingActiveSafe(false)
        redrawHandler.removeCallbacks(redrawRunnable)
        redrawHandler.removeCallbacks(startupWatchdog)
        Log.d(TAG, "onPause")
        super.onPause()
    }

    override fun onStop() {
        Log.d(TAG, "onStop")
        super.onStop()
    }

    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        if (hasFocus) {
            scheduleFelraxRedraws()
        }
    }

    override fun onConfigurationChanged(newConfig: Configuration) {
        super.onConfigurationChanged(newConfig)
        Log.d(TAG, "onConfigurationChanged")
        scheduleFelraxRedraws()
    }

    private external fun nativeRequestRedraw()
    private external fun nativeSetRenderingActive(active: Boolean)

    protected open fun onNativeUiReady() = Unit

    fun markNativeUiReady() {
        nativeUiReady = true
        FelraxUiLifecycle.markRunning(this)
        redrawHandler.removeCallbacks(startupWatchdog)
        runOnUiThread {
            onNativeUiReady()
            scheduleFelraxRedraws()
        }
    }

    private fun scheduleFelraxRedraws() {
        redrawHandler.removeCallbacks(redrawRunnable)
        REDRAW_DELAYS_MS.forEach { delay ->
            redrawHandler.postDelayed(redrawRunnable, delay)
        }
    }

    private fun requestFelraxRedrawNow() {
        if (!activityResumed) {
            return
        }
        val decor = window.decorView
        if (!decor.isAttachedToWindow) {
            return
        }
        decor.requestLayout()
        decor.invalidate()
        decor.postInvalidateOnAnimation()
        try {
            nativeRequestRedraw()
        } catch (error: UnsatisfiedLinkError) {
            Log.e(TAG, "Native redraw entry point is unavailable", error)
        }
    }

    private fun setNativeRenderingActiveSafe(active: Boolean) {
        try {
            nativeSetRenderingActive(active)
        } catch (error: UnsatisfiedLinkError) {
            Log.e(TAG, "Native renderer lifecycle entry point is unavailable", error)
        }
    }

    fun imeInsetBottom(): Int {
        val decor = window.decorView
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            return decor.rootWindowInsets
                ?.getInsets(WindowInsets.Type.ime())
                ?.bottom
                ?: 0
        }

        val visible = Rect()
        decor.getWindowVisibleDisplayFrame(visible)
        return (decor.rootView.height - visible.bottom).coerceAtLeast(0)
    }

    fun hasQrCamera(): Boolean =
        CameraCapture.hasQrCamera(this)

    fun startQrScan() {
        runOnUiThread {
            CameraCapture.startQrScan(this) { result -> qrScanResult = result }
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

    fun openTakFile() {
        runOnUiThread {
            startActivityForResult(
                Intent(Intent.ACTION_OPEN_DOCUMENT).apply {
                    addCategory(Intent.CATEGORY_OPENABLE)
                    type = "application/octet-stream"
                    putExtra(
                        Intent.EXTRA_MIME_TYPES,
                        arrayOf(
                            "application/zip",
                            "application/x-pkcs12",
                            "application/x-pem-file",
                            "application/octet-stream",
                            "text/plain",
                        ),
                    )
                },
                REQ_OPEN_TAK_FILE,
            )
        }
    }

    @Synchronized
    fun pollTakFileSelectionResult(): String? =
        takFileSelectionResult.also { takFileSelectionResult = null }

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

    fun openLocalTileFile(extensionsCsv: String) {
        val extensions = extensionsCsv.split(',').map { it.trim().lowercase() }.filter { it.isNotEmpty() }
        pendingLocalTileExtensions = extensions.toSet()
        runOnUiThread {
            startActivityForResult(
                Intent(Intent.ACTION_OPEN_DOCUMENT).apply {
                    addCategory(Intent.CATEGORY_OPENABLE)
                    type = "application/octet-stream"
                    putExtra(Intent.EXTRA_MIME_TYPES, arrayOf("application/octet-stream", "application/vnd.sqlite3", "application/vnd.pmtiles"))
                },
                REQ_OPEN_LOCAL_TILE,
            )
        }
    }

    fun openXyzTileDirectory() {
        runOnUiThread {
            startActivityForResult(
                Intent(Intent.ACTION_OPEN_DOCUMENT_TREE).addFlags(
                    Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION,
                ),
                REQ_OPEN_XYZ_DIRECTORY,
            )
        }
    }

    @Synchronized
    fun pollLocalTileSelectionResult(): String? =
        localTileSelectionResult.also { localTileSelectionResult = null }

    fun readXyzTile(treeUri: String, z: Int, x: Int, y: Int): ByteArray? {
        val root = DocumentFile.fromTreeUri(this, Uri.parse(treeUri)) ?: return null
        val zDir = root.findFile(z.toString())?.takeIf { it.isDirectory } ?: return null
        val xDir = zDir.findFile(x.toString())?.takeIf { it.isDirectory } ?: return null
        for (extension in arrayOf("png", "jpg", "jpeg", "webp")) {
            val tile = xDir.findFile("$y.$extension") ?: continue
            return contentResolver.openInputStream(tile.uri)?.use { it.readBytes() }
        }
        return null
    }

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
            REQ_OPEN_TAK_FILE -> {
                val uri = data?.data
                if (resultCode != RESULT_OK || uri == null) {
                    takFileSelectionResult = "error:TAK file selection was cancelled."
                    return
                }
                takFileSelectionResult = try {
                    val displayName = contentResolver.query(
                        uri,
                        arrayOf(OpenableColumns.DISPLAY_NAME),
                        null,
                        null,
                        null,
                    )?.use { cursor ->
                        if (cursor.moveToFirst()) cursor.getString(0) else null
                    } ?: "tak-package"
                    val safeName = displayName.replace(Regex("[^A-Za-z0-9._-]"), "_")
                    val directory = java.io.File(filesDir, "tak_imports").apply { mkdirs() }
                    val destination = java.io.File(directory, "${System.currentTimeMillis()}-$safeName")
                    contentResolver.openInputStream(uri)?.use { input ->
                        destination.outputStream().use { output -> input.copyTo(output) }
                    } ?: error("Unable to read the selected TAK file.")
                    destination.absolutePath
                } catch (error: Throwable) {
                    "error:${error.message ?: "Unable to import the selected TAK file."}"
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
            REQ_OPEN_LOCAL_TILE -> {
                val uri = data?.data
                if (resultCode != RESULT_OK || uri == null) {
                    localTileSelectionResult = "error:Tile file selection was cancelled."
                    return
                }
                localTileSelectionResult = try {
                    val displayName = contentResolver.query(
                        uri,
                        arrayOf(OpenableColumns.DISPLAY_NAME),
                        null,
                        null,
                        null,
                    )?.use { cursor ->
                        if (cursor.moveToFirst()) cursor.getString(0) else null
                    } ?: "offline-tiles"
                    val extension = displayName.substringAfterLast('.', "").lowercase()
                    if (extension !in pendingLocalTileExtensions) {
                        error("Select a ${pendingLocalTileExtensions.joinToString(" or .", prefix = ".")} file.")
                    }
                    val safeName = displayName.replace(Regex("[^A-Za-z0-9._-]"), "_")
                    val directory = java.io.File(filesDir, "local_tiles").apply { mkdirs() }
                    val destination = java.io.File(directory, "${System.currentTimeMillis()}-$safeName")
                    contentResolver.openInputStream(uri)?.use { input ->
                        destination.outputStream().use { output -> input.copyTo(output) }
                    } ?: error("Unable to read the selected tile archive.")
                    destination.absolutePath
                } catch (error: Throwable) {
                    "error:${error.message ?: "Unable to import the selected tile archive."}"
                }
            }
            REQ_OPEN_XYZ_DIRECTORY -> {
                val uri = data?.data
                if (resultCode != RESULT_OK || uri == null) {
                    localTileSelectionResult = "error:Tile directory selection was cancelled."
                    return
                }
                localTileSelectionResult = try {
                    contentResolver.takePersistableUriPermission(
                        uri,
                        Intent.FLAG_GRANT_READ_URI_PERMISSION,
                    )
                    uri.toString()
                } catch (error: Throwable) {
                    "error:${error.message ?: "Unable to retain access to the tile directory."}"
                }
            }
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
        FelraxUiLifecycle.markStopping(this)
        Log.i(TAG, "Native UI teardown starting pid=${Process.myPid()}")
        setNativeRenderingActiveSafe(false)
        redrawHandler.removeCallbacks(redrawRunnable)
        redrawHandler.removeCallbacks(startupWatchdog)
        val shouldRetireUiProcess = isFinishing && !isChangingConfigurations
        if (::runtimeHost.isInitialized) {
            if (shouldRetireUiProcess && !keepRuntimeOnFinish()) {
                Log.i(TAG, "Requesting runtime shutdown pid=${Process.myPid()}")
                runtimeHost.requestExit(killProcessOnExit = true)
            }
            Log.d(TAG, "Closing runtime host connection pid=${Process.myPid()}")
            runtimeHost.close()
        }
        if (shouldRetireUiProcess && keepRuntimeOnFinish()) {
            embeddedRuntime?.close()
            embeddedRuntime = null
            FelraxRuntime.stop()
            if (terminateUiProcessOnFinish()) {
                redrawHandler.postDelayed({ Process.killProcess(Process.myPid()) }, 150L)
            }
        }
        if (shouldRetireUiProcess) {
            Log.i(TAG, "Retiring native UI process after activity removal")
        }
        Log.i(
            TAG,
            "onDestroy finishing=$isFinishing changingConfiguration=$isChangingConfigurations",
        )
        super.onDestroy()
        Log.i(TAG, "Native activity teardown returned pid=${Process.myPid()}")
    }

    fun recoverNativeRecreation() {
        if (nativeRecoveryStarted) {
            return
        }
        nativeRecoveryStarted = true
        Log.w(TAG, "Stale native process detected; relaunching cleanly")
        FelraxUiLifecycle.markStopping(this)
        sendBroadcast(
            Intent(this, FelraxRecoveryReceiver::class.java)
                .setAction(FelraxRecoveryReceiver.ACTION_RECOVER_NATIVE_UI)
                .putExtra(FelraxRecoveryReceiver.EXTRA_STALE_PID, Process.myPid()),
        )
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
        if (locationServiceStartRequested) {
            return
        }
        locationServiceStartRequested = true
        try {
            val serverUrl = runtimeServerUrl()
            if (serverUrl != null) {
                embeddedRuntime = FelraxRuntime.start(
                    applicationContext,
                    FelraxConfig(
                        transport = createTransport(serverUrl),
                        defaultProtocol = FelraxGroupProtocol.STATIC_GROUP_KEY,
                    ),
                ).also { it.startLocation() }
            }
            runtimeHost.startService(
                serverUrl = serverUrl,
                attachUi = true,
                killProcessOnExit = !keepRuntimeOnFinish(),
            )
            requestBatteryExemptionOnce()
        } catch (t: Throwable) {
            locationServiceStartRequested = false
            Log.e("FelraxActivity", "Unable to start location service", t)
        }
    }

    protected open fun runtimeServerUrl(): String? = null

    protected open fun createTransport(serverUrl: String): FelraxTransport =
        FelraxRestTransport(serverUrl)

    protected open fun keepRuntimeOnFinish(): Boolean = false

    protected open fun terminateUiProcessOnFinish(): Boolean = false

    private fun attachRuntimeLease() {
        runtimeHost.bind(
            uiToken = uiLeaseToken,
            onConnected = { client ->
                Log.d(TAG, "Runtime service connected")
            },
            onDisconnected = {
                Log.w(TAG, "Runtime service disconnected")
            },
            onError = { error -> Log.w(TAG, "Runtime service bind failed: ${error.message}") },
        )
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

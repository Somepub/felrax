package app.felrax

import android.Manifest
import android.app.NativeActivity
import android.app.AlertDialog
import android.content.ActivityNotFoundException
import android.content.ComponentCallbacks2
import android.content.ComponentName
import android.content.Intent
import android.content.pm.PackageManager
import android.content.res.Configuration
import android.os.Build
import android.os.Binder
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.os.Process
import android.util.Log
import android.view.WindowManager
import android.provider.Settings
import android.provider.OpenableColumns
import android.provider.MediaStore
import androidx.core.content.FileProvider
import androidx.documentfile.provider.DocumentFile
import androidx.core.content.ContextCompat
import androidx.core.net.toUri
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import ee.felrax.rust.ime.glue.ImeView
import ee.felrax.runtime.LocationProvider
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
        const val REQ_OPEN_IMAGE = 1008
        const val REQ_CAPTURE_IMAGE = 1009
        const val REQ_CAPTURE_IMAGE_CAMERA_PERMISSION = 1010
        const val REQ_BACKGROUND_LOCATION = 1011
        const val MAX_IMAGE_IMPORT_BYTES = 32L * 1024L * 1024L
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

    private var notificationPermissionRequested = false
    private var notificationPermissionRequestPending = false
    private var backgroundLocationPromptShown = false
    @Volatile private var qrScanResult: String? = null
    @Volatile private var encfxImportResult: String? = null
    @Volatile private var encfxExportResult: String? = null
    @Volatile private var takFileSelectionResult: String? = null
    private var pendingEncfxContents: String? = null
    private var pendingLocalTileExtensions: Set<String> = emptySet()
    @Volatile private var localTileSelectionResult: String? = null
    @Volatile private var imageFileSelectionResult: String? = null
    private var pendingImageCapturePath: String? = null
    private var pendingImageCapturePermission = false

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
        window.setSoftInputMode(
            WindowManager.LayoutParams.SOFT_INPUT_ADJUST_RESIZE or
                WindowManager.LayoutParams.SOFT_INPUT_STATE_ALWAYS_HIDDEN,
        )
        try {
            ImeView.install(this)
        } catch (error: RuntimeException) {
            Log.e(TAG, "Unable to install the Android IME host during activity startup", error)
        }
        runtimeHost = FelraxRuntimeHost(this)
        LocationProvider.setHostActivity(this)
        ensureLocationService()
        attachRuntimeLease()
    }

    override fun onStart() {
        super.onStart()
        runtimeHost.setUiVisible(true)
        setNativeAppForegroundSafe(true)
        Log.d(TAG, "onStart")
    }

    override fun onResume() {
        super.onResume()
        activityResumed = true
        setNativeRenderingActiveSafe(true)
        Log.d(TAG, "onResume")
        LocationProvider.setHostActivity(this)
        ensureLocationService()
        scheduleFelraxRedraws()
        if (!nativeUiReady) {
            redrawHandler.removeCallbacks(startupWatchdog)
            redrawHandler.postDelayed(startupWatchdog, STARTUP_TIMEOUT_MS)
        }
    }

    override fun onPause() {
        activityResumed = false
        setNativeRenderingActiveSafe(false)
        redrawHandler.removeCallbacks(redrawRunnable)
        redrawHandler.removeCallbacks(startupWatchdog)
        LocationProvider.setHostActivity(null)
        Log.d(TAG, "onPause")
        super.onPause()
    }

    override fun onStop() {
        runtimeHost.setUiVisible(false)
        setNativeAppForegroundSafe(false)
        Log.d(TAG, "onStop")
        super.onStop()
    }

    override fun onLowMemory() {
        super.onLowMemory()
        nativeRequestMemoryTrim(true)
    }

    override fun onTrimMemory(level: Int) {
        super.onTrimMemory(level)
        if (level >= ComponentCallbacks2.TRIM_MEMORY_RUNNING_LOW) {
            nativeRequestMemoryTrim(true)
        } else if (level >= ComponentCallbacks2.TRIM_MEMORY_RUNNING_MODERATE) {
            nativeRequestMemoryTrim(false)
        }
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
    private external fun nativeRequestMemoryTrim(aggressive: Boolean)
    private external fun nativeSetRenderingActive(active: Boolean)
    private external fun nativeSetAppForeground(foreground: Boolean)
    private external fun nativeResetUiState()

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

    private fun setNativeAppForegroundSafe(foreground: Boolean) {
        try {
            nativeSetAppForeground(foreground)
        } catch (error: UnsatisfiedLinkError) {
            Log.e(TAG, "Notification foreground entry point is unavailable", error)
        }
    }

    fun imeInsetBottom(): Int {
        val insets = ViewCompat.getRootWindowInsets(window.decorView) ?: return 0
        return if (insets.isVisible(WindowInsetsCompat.Type.ime())) {
            insets.getInsets(WindowInsetsCompat.Type.ime()).bottom
        } else {
            0
        }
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

    fun openImageFile() {
        runOnUiThread {
            startActivityForResult(
                Intent(Intent.ACTION_OPEN_DOCUMENT).apply {
                    addCategory(Intent.CATEGORY_OPENABLE)
                    type = "image/*"
                },
                REQ_OPEN_IMAGE,
            )
        }
    }

    fun captureImageFile() {
        Log.i(TAG, "Image capture requested")
        runOnUiThread {
            try {
                if (ContextCompat.checkSelfPermission(this, Manifest.permission.CAMERA)
                    != PackageManager.PERMISSION_GRANTED
                ) {
                    pendingImageCapturePermission = true
                    requestPermissions(
                        arrayOf(Manifest.permission.CAMERA),
                        REQ_CAPTURE_IMAGE_CAMERA_PERMISSION,
                    )
                    return@runOnUiThread
                }
                launchImageCapture()
            } catch (error: Throwable) {
                Log.e(TAG, "Camera capture request failed", error)
                imageFileSelectionResult = "error:${error.message ?: "Camera capture request failed."}"
            }
        }
    }

    private fun launchImageCapture() {
        val destination = java.io.File(cacheDir, "felrax-camera-${System.nanoTime()}.jpg")
        val outputUri = try {
            FileProvider.getUriForFile(this, "$packageName.fileprovider", destination)
        } catch (error: Throwable) {
            Log.e(TAG, "Unable to prepare camera capture", error)
            imageFileSelectionResult = "error:${error.message ?: "Unable to prepare camera capture."}"
            return
        }
        val intent = Intent(MediaStore.ACTION_IMAGE_CAPTURE).apply {
            putExtra(MediaStore.EXTRA_OUTPUT, outputUri)
            addFlags(Intent.FLAG_GRANT_WRITE_URI_PERMISSION or Intent.FLAG_GRANT_READ_URI_PERMISSION)
            clipData = android.content.ClipData.newRawUri("Felrax image", outputUri)
        }
        pendingImageCapturePath = destination.absolutePath
        try {
            startActivityForResult(intent, REQ_CAPTURE_IMAGE)
        } catch (error: ActivityNotFoundException) {
            pendingImageCapturePath = null
            destination.delete()
            Log.e(TAG, "No camera app can handle image capture", error)
            imageFileSelectionResult = "error:No camera app is available."
        } catch (error: Throwable) {
            pendingImageCapturePath = null
            destination.delete()
            Log.e(TAG, "Unable to open camera for image capture", error)
            imageFileSelectionResult = "error:${error.message ?: "Unable to open the camera."}"
        }
    }

    @Synchronized
    fun pollImageFileSelectionResult(): String? =
        imageFileSelectionResult.also { imageFileSelectionResult = null }

    @Synchronized
    fun pollLocalTileSelectionResult(): String? =
        localTileSelectionResult.also { localTileSelectionResult = null }

    fun readXyzTile(treeUri: String, z: Int, x: Int, y: Int): ByteArray? {
        val root = DocumentFile.fromTreeUri(this, treeUri.toUri()) ?: return null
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
            REQ_OPEN_IMAGE -> {
                val uri = data?.data
                if (resultCode != RESULT_OK || uri == null) {
                    imageFileSelectionResult = "cancelled"
                    return
                }
                imageFileSelectionResult = try {
                    val displayName = contentResolver.query(
                        uri,
                        arrayOf(OpenableColumns.DISPLAY_NAME),
                        null,
                        null,
                        null,
                    )?.use { cursor ->
                        if (cursor.moveToFirst()) cursor.getString(0) else null
                    } ?: "image"
                    val safeName = displayName.replace(Regex("[^A-Za-z0-9._-]"), "_")
                    val destination = java.io.File(
                        cacheDir,
                        "felrax-image-${System.nanoTime()}-$safeName",
                    )
                    try {
                        contentResolver.openInputStream(uri)?.use { input ->
                            destination.outputStream().use { output ->
                                val buffer = ByteArray(8192)
                                var total = 0L
                                while (true) {
                                    val count = input.read(buffer)
                                    if (count < 0) break
                                    total += count
                                    if (total > MAX_IMAGE_IMPORT_BYTES) {
                                        error("Selected image is larger than 32 MiB.")
                                    }
                                    output.write(buffer, 0, count)
                                }
                            }
                        } ?: error("Unable to read the selected image.")
                        destination.absolutePath
                    } catch (error: Exception) {
                        destination.delete()
                        throw error
                    }
                } catch (error: Throwable) {
                    "error:${error.message ?: "Unable to import the selected image."}"
                }
            }
            REQ_CAPTURE_IMAGE -> {
                val path = pendingImageCapturePath
                pendingImageCapturePath = null
                if (resultCode != RESULT_OK || path == null) {
                    path?.let { java.io.File(it).delete() }
                    imageFileSelectionResult = "cancelled"
                    return
                }
                val captured = java.io.File(path)
                imageFileSelectionResult = when {
                    !captured.isFile || captured.length() == 0L -> {
                        captured.delete()
                        "error:The camera did not return an image."
                    }
                    captured.length() > MAX_IMAGE_IMPORT_BYTES -> {
                        captured.delete()
                        "error:Captured image is larger than 32 MiB."
                    }
                    else -> captured.absolutePath
                }
            }
        }
    }

    @Deprecated("Android's legacy back callback is required by NativeActivity")
    override fun onBackPressed() {
        moveTaskToBack(true)
    }

    override fun onDestroy() {
        val shouldRetireUiProcess = isFinishing && !isChangingConfigurations
        if (shouldRetireUiProcess && keepRuntimeOnFinish()) {
            FelraxUiLifecycle.markDetached(this)
        } else {
            FelraxUiLifecycle.markStopping(this)
        }
        Log.i(TAG, "Native UI teardown starting pid=${Process.myPid()}")
        setNativeRenderingActiveSafe(false)
        redrawHandler.removeCallbacks(redrawRunnable)
        redrawHandler.removeCallbacks(startupWatchdog)
        if (shouldRetireUiProcess && keepRuntimeOnFinish()) {
            NATIVE_ACTIVITY_STARTED.set(false)
        }
        if (::runtimeHost.isInitialized) {
            if (shouldRetireUiProcess && !keepRuntimeOnFinish()) {
                Log.i(TAG, "Requesting runtime shutdown pid=${Process.myPid()}")
                runtimeHost.requestExit(killProcessOnExit = true)
            }
            Log.d(TAG, "Closing runtime host connection pid=${Process.myPid()}")
            runtimeHost.close()
        }
        if (shouldRetireUiProcess) {
            Log.i(TAG, "Retiring native UI process after activity removal")
        }
        Log.i(
            TAG,
            "onDestroy finishing=$isFinishing changingConfiguration=$isChangingConfigurations",
        )
        // NativeActivity blocks until android_main returns, even for OS-initiated teardown.
        runCatching { nativeResetUiState() }
            .onFailure { Log.w(TAG, "Unable to signal native UI teardown", it) }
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
            notificationPermissionRequestPending = true
            requestPermissions(
                arrayOf(Manifest.permission.POST_NOTIFICATIONS),
                REQ_NOTIFICATIONS,
            )
            return
        }

        // Do not race Android's notification prompt with a location permission prompt.
        if (notificationPermissionRequestPending) return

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
            getSharedPreferences("felrax_location_permission", MODE_PRIVATE)
                .edit()
                .putBoolean("foreground_declined", false)
                .apply()
            startFelraxService()
            LocationProvider.startFromContext(applicationContext)
            requestBackgroundLocationAccess()
            return
        }

        val permissionWasDeclined = getSharedPreferences(
            "felrax_location_permission",
            MODE_PRIVATE,
        ).getBoolean("foreground_declined", false)
        if (!permissionWasDeclined) LocationProvider.requestLocationPermission(this)
    }

    private fun requestBackgroundLocationAccess() {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.Q || !activityResumed) return

        val preferences = getSharedPreferences("felrax_location_permission", MODE_PRIVATE)
        val backgroundPermissionGranted = ContextCompat.checkSelfPermission(
            this,
            Manifest.permission.ACCESS_BACKGROUND_LOCATION,
        ) == PackageManager.PERMISSION_GRANTED
        if (backgroundPermissionGranted) {
            preferences.edit()
                .putBoolean("background_location_prompt_shown", false)
                .apply()
            return
        }


        val requestFlowShown = preferences.getBoolean(
            "background_location_prompt_shown",
            false,
        )
        if (requestFlowShown || backgroundLocationPromptShown) return
        backgroundLocationPromptShown = true

        val optionLabel = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            packageManager.getBackgroundPermissionOptionLabel().toString()
        } else {
            "Allow all the time"
        }
        val settingsGrantRequired = Build.VERSION.SDK_INT >= Build.VERSION_CODES.R
        val message = if (settingsGrantRequired) {
            "To let Felrax resume location sharing if Android restarts its service in the background, open App info → Permissions → Location and select ‘$optionLabel’."
        } else {
            "Allow background location so Felrax can resume sharing if Android restarts its service while the app is in the background."
        }

        AlertDialog.Builder(this)
            .setTitle("Allow background location")
            .setMessage(message)
            .setPositiveButton(if (settingsGrantRequired) "Open settings" else "Continue") { _, _ ->
                if (settingsGrantRequired) {
                    val settingsIntent = Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS).apply {
                        data = "package:$packageName".toUri()
                    }
                    try {
                        startActivity(settingsIntent)
                        preferences.edit()
                            .putBoolean("background_location_prompt_shown", true)
                            .apply()
                    } catch (error: ActivityNotFoundException) {
                        Log.w(TAG, "Unable to open app location settings", error)
                    }
                } else {
                    requestPermissions(
                        arrayOf(Manifest.permission.ACCESS_BACKGROUND_LOCATION),
                        REQ_BACKGROUND_LOCATION,
                    )
                }
            }
            .setNegativeButton("Not now") { _, _ ->
                preferences.edit()
                    .putBoolean("background_location_prompt_shown", true)
                    .apply()
            }
            .show()
    }

    override fun onRequestPermissionsResult(
        requestCode: Int,
        permissions: Array<out String>,
        grantResults: IntArray,
    ) {
        super.onRequestPermissionsResult(requestCode, permissions, grantResults)

        when (requestCode) {
            REQ_CAPTURE_IMAGE_CAMERA_PERMISSION -> {
                val capturePending = pendingImageCapturePermission
                pendingImageCapturePermission = false
                if (!capturePending) return
                if (grantResults.firstOrNull() == PackageManager.PERMISSION_GRANTED) {
                    launchImageCapture()
                } else {
                    imageFileSelectionResult = "error:Camera permission is required to capture an image."
                }
            }
            REQ_NOTIFICATIONS -> {
                notificationPermissionRequestPending = false
                ensureLocationPermissionAndStartService()
            }

            REQ_LOCATION -> {
                val granted = ContextCompat.checkSelfPermission(
                    this,
                    Manifest.permission.ACCESS_FINE_LOCATION,
                ) == PackageManager.PERMISSION_GRANTED || ContextCompat.checkSelfPermission(
                    this,
                    Manifest.permission.ACCESS_COARSE_LOCATION,
                ) == PackageManager.PERMISSION_GRANTED
                getSharedPreferences("felrax_location_permission", MODE_PRIVATE)
                    .edit()
                    .putBoolean("foreground_declined", !granted)
                    .apply()
                LocationProvider.onLocationPermissionResult(granted)
                if (granted) {
                    ensureLocationPermissionAndStartService()
                }
            }

            REQ_BACKGROUND_LOCATION -> {
                val granted = ContextCompat.checkSelfPermission(
                    this,
                    Manifest.permission.ACCESS_BACKGROUND_LOCATION,
                ) == PackageManager.PERMISSION_GRANTED
                getSharedPreferences("felrax_location_permission", MODE_PRIVATE)
                    .edit()
                    .putBoolean("background_location_prompt_shown", !granted)
                    .apply()
                Log.i(TAG, "Background location permission granted=$granted")
            }
        }
    }

    private fun startFelraxService() {
        if (locationServiceStartRequested) {
            return
        }
        locationServiceStartRequested = true
        try {
            runtimeHost.startService(
                attachUi = true,
                killProcessOnExit = !keepRuntimeOnFinish(),
            )
        } catch (t: Throwable) {
            locationServiceStartRequested = false
            Log.e("FelraxActivity", "Unable to start location service", t)
        }
    }

    protected open fun keepRuntimeOnFinish(): Boolean = true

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

}

package ee.felrax.runtime

import android.app.Activity
import android.app.ActivityManager
import android.app.Application
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.PackageManager
import android.location.Location
import android.location.LocationManager
import android.location.GnssStatus
import android.hardware.Sensor
import android.hardware.SensorEvent
import android.hardware.SensorEventListener
import android.hardware.SensorManager
import android.hardware.GeomagneticField
import android.hardware.display.DisplayManager
import android.os.Handler
import android.os.HandlerThread
import android.os.Bundle
import android.os.Looper
import android.os.PowerManager
import android.os.SystemClock
import android.util.Log
import android.view.Surface
import android.view.Display
import androidx.core.location.LocationListenerCompat
import androidx.core.location.LocationManagerCompat
import androidx.core.location.LocationRequestCompat
import java.lang.ref.WeakReference

object LocationProvider : LocationListenerCompat {

    init {
        System.loadLibrary("felrax_android")
    }

    private var locationManager: LocationManager? = null
    private var handlerThread: HandlerThread? = null
    private var handler: Handler? = null
    private var gnssCallback: GnssStatus.Callback? = null
    private var gpsProbeListener: LocationListenerCompat? = null
    private var gpsProbeTask: Runnable? = null
    private var gpsProbeBackoffMs = 0L
    private var lastGpsProbeFix: Location? = null
    private var lifecycleCallbacks: Application.ActivityLifecycleCallbacks? = null
    private var providerStateReceiver: BroadcastReceiver? = null
    private var startedActivities = 0
    private var hostActivity: WeakReference<Activity>? = null
    private var permissionRequestPending = false
    private var permissionDeniedNeedsSync = false
    private var requestPermissionWhenResumed = false
    private var hasReceivedConfiguration = false
    private var requestGeneration = 0L
    private var activeProviderCode = 0
    private var activeProviderName: String? = null
    private var automaticProviderSelection = false
    private var lastAcceptedLocation: Location? = null
    private var sensorManager: SensorManager? = null
    private var orientationListener: SensorEventListener? = null
    private var orientationReliable = true
    private var orientationDisplayRotation = Surface.ROTATION_0
    private var orientationDisplayManager: DisplayManager? = null
    private var orientationDisplayListener: DisplayManager.DisplayListener? = null
    private var headingDeclinationDeg = 0.0
    private var lastHeadingDeg = Double.NaN
    private var lastHeadingSentDeg = Double.NaN
    private var lastHeadingEmitElapsedMs = 0L
    private var lastHeadingUpdateElapsedMs = 0L

    private var appContext: Context? = null

    @Volatile
    private var usingGps = false
    @Volatile
    private var hasGpsFix = false

    private var enabled = false
    private var intervalMs = 1000L
    private var powerMode = POWER_MODE_ADAPTIVE
    private var adaptiveIntervalMs = FAST_LOCATION_INTERVAL_MS
    private var adaptiveReferenceLocation: Location? = null
    private var adaptiveStationarySinceMs = 0L
    @Volatile
    private var selectedProvider = GNSS_PROVIDER_ID

    @Volatile
    private var foregroundActive = false
    private var screenInteractive = true

    private const val LOCATION_PERMISSION_REQUEST_CODE = 1001
    private const val GNSS_PROVIDER_ID = 1
    private const val NETWORK_PROVIDER_ID = 2
    private const val MAX_LAST_KNOWN_AGE_MS = 30_000L
    private const val AUTO_GNSS_PROBE_INTERVAL_MS = 5_000L
    private const val GNSS_PROBE_WINDOW_MS = 20_000L
    private const val GNSS_PROBE_INTERACTIVE_RETRY_MS = 10_000L
    private const val GNSS_PROBE_BACKGROUND_RETRY_MS = 60_000L
    private const val GNSS_PROBE_MAX_RETRY_MS = 300_000L
    private const val ADAPTIVE_BACKGROUND_MIN_INTERVAL_MS = 30_000L
    private const val ADAPTIVE_BACKGROUND_MAX_INTERVAL_MS = 60_000L
    private const val MAX_GNSS_PROBE_AGE_MS = AUTO_GNSS_PROBE_INTERVAL_MS
    private const val FAST_LOCATION_INTERVAL_MS = 1_000L
    private const val BATTERY_SAVER_MIN_INTERVAL_MS = 30_000L
    private const val ADAPTIVE_SETTLED_INTERVAL_MS = 5_000L
    private const val ADAPTIVE_STATIONARY_INTERVAL_MS = 15_000L
    private const val ADAPTIVE_SETTLED_AFTER_MS = 15_000L
    private const val ADAPTIVE_STATIONARY_AFTER_MS = 60_000L
    private const val ADAPTIVE_MOVEMENT_METERS = 2.5f
    private const val POWER_MODE_ADAPTIVE = 0
    private const val POWER_MODE_BATTERY_SAVER = 1
    private const val POWER_MODE_CONTINUOUS = 2
    private const val HEADING_EMIT_INTERVAL_MS = 100L
    private const val HEADING_EMIT_DELTA_DEG = 0.75
    private const val HEADING_FILTER_ALPHA = 0.35
    private const val HEADING_MAX_RATE_DEG_PER_SECOND = 900.0
    private val mainHandler = Handler(Looper.getMainLooper())

    @JvmStatic
    @Synchronized
    fun configure(value: Boolean, ms: Long, provider: Int, mode: Int, automatic: Boolean) {
        syncPermissionDenied()
        val wasEnabled = enabled
        val requestPermissionForEnable = hasReceivedConfiguration && !wasEnabled && value
        hasReceivedConfiguration = true
        val nextIntervalMs = ms.coerceAtLeast(100L)
        val nextPowerMode = mode.coerceIn(POWER_MODE_ADAPTIVE, POWER_MODE_CONTINUOUS)
        val changed = enabled != value ||
            intervalMs != nextIntervalMs ||
            selectedProvider != provider ||
            powerMode != nextPowerMode ||
            automaticProviderSelection != automatic
        enabled = value
        FelraxRuntimeService.refreshLocationSharingNotification()
        intervalMs = nextIntervalMs
        selectedProvider = provider
        powerMode = nextPowerMode
        automaticProviderSelection = automatic
        if (!changed) {
            if (enabled && locationManager == null) {
                appContext?.let { startLocationInternal(it) }
            }
            return
        }
        resetAdaptiveCadence()
        Log.i(
            "app.felrax",
            "Location configured enabled=$value reportInterval=${intervalMs}ms provider=$provider powerMode=$powerMode"
        )
        if (enabled && appContext != null && !hasLocationPermission(appContext!!)) {
            dispatchNativeProviderStatus(selectedProvider, 3, 0, 0, false)
            if (requestPermissionForEnable) requestPermissionFromSettings()
            return
        }
        if (!enabled) {
            stop()
        } else if (locationManager == null) {
            appContext?.let { startLocationInternal(it) }
        } else {
            restartSelectedProvider()
        }
    }

    @JvmStatic
    @Synchronized
    fun isLocationSharingEnabled(): Boolean = enabled

    @JvmStatic
    @Synchronized
    fun stopSharingFromNotification(): Boolean {
        if (!nativeOnStopSharingRequested()) return false
        if (enabled) {
            enabled = false
            stop()
        }
        FelraxRuntimeService.refreshLocationSharingNotification()
        return true
    }

    @JvmStatic
    @Synchronized
    fun selectProvider(provider: Int) {
        if (selectedProvider == provider) return
        selectedProvider = provider
        if (!enabled || locationManager == null || handlerThread == null) return
        restartSelectedProvider()
    }

    @JvmStatic
    @Synchronized
    fun setForegroundActive(active: Boolean) {
        if (foregroundActive == active) return
        val wasInteractive = isUiInteractive()
        foregroundActive = active
        if (wasInteractive != isUiInteractive()) applyVisibilityCadence()
    }

    private fun isUiInteractive(): Boolean = foregroundActive && screenInteractive

    @Synchronized
    private fun updateScreenInteractive(interactive: Boolean) {
        val wasInteractive = isUiInteractive()
        screenInteractive = interactive
        if (wasInteractive != isUiInteractive()) applyVisibilityCadence()
    }

    private fun applyVisibilityCadence() {
        resetAdaptiveCadence()
        if (isUiInteractive()) {
            startOrientationSensor()
        } else {
            stopOrientationSensor()
        }
        val provider = activeProviderName ?: return
        if (!enabled || powerMode != POWER_MODE_ADAPTIVE) return
        stopGpsRecovery()
        reRegisterContinuousProvider(provider, requestGeneration)
    }

    @JvmStatic
    fun start(activity: Activity) {
        activity.runOnUiThread {
            if (!hasLocationPermission(activity)) {
                Log.i("app.felrax", "Location permission unavailable; not starting provider")
                dispatchNativeProviderStatus(selectedProvider, 3, 0, 0, false)
                return@runOnUiThread
            }
            startLocationInternal(activity)
        }
    }

    @JvmStatic
    @Synchronized
    fun setHostActivity(activity: Activity?) {
        hostActivity = activity?.let(::WeakReference)
        if (activity != null) {
            appContext = activity.applicationContext
            syncPermissionDenied()
            if (requestPermissionWhenResumed && enabled && !hasLocationPermission(activity)) {
                requestPermissionWhenResumed = false
                requestLocationPermission(activity)
            }
        }
    }

    @JvmStatic
    @Synchronized
    fun requestLocationPermission(activity: Activity) {
        if (hasLocationPermission(activity)) {
            permissionRequestPending = false
            startLocationInternal(activity.applicationContext)
            return
        }
        if (permissionRequestPending) return
        permissionRequestPending = true
        activity.runOnUiThread {
            if (activity.isFinishing || activity.isDestroyed) {
                permissionRequestPending = false
                return@runOnUiThread
            }
            activity.requestPermissions(
                arrayOf(
                    android.Manifest.permission.ACCESS_FINE_LOCATION,
                    android.Manifest.permission.ACCESS_COARSE_LOCATION,
                ),
                LOCATION_PERMISSION_REQUEST_CODE,
            )
            Log.i("app.felrax", "Requested location permission")
        }
    }

    @JvmStatic
    @Synchronized
    fun onLocationPermissionResult(granted: Boolean) {
        permissionRequestPending = false
        if (granted) {
            appContext?.let(::startLocationInternal)
        } else {
            enabled = false
            stop()
            permissionDeniedNeedsSync = !nativeOnPermissionDenied()
        }
    }

    @Synchronized
    private fun syncPermissionDenied() {
        if (!permissionDeniedNeedsSync) return
        permissionDeniedNeedsSync = false
        permissionDeniedNeedsSync = !nativeOnPermissionDenied()
    }

    @JvmStatic
    @Synchronized
    fun startFromContext(ctx: Context) {
        val context = ctx.applicationContext
        appContext = context
        observeForegroundState(context)

        val hasFine =
            context.checkSelfPermission(android.Manifest.permission.ACCESS_FINE_LOCATION) ==
                    PackageManager.PERMISSION_GRANTED

        val hasCoarse =
            context.checkSelfPermission(android.Manifest.permission.ACCESS_COARSE_LOCATION) ==
                    PackageManager.PERMISSION_GRANTED

        if (!hasFine && !hasCoarse) {
            Log.w("app.felrax", "Location permission not granted; provider remains disabled")
            if (locationManager != null || handlerThread != null) stop()
            dispatchNativeProviderStatus(selectedProvider, 3, 0, 0, false)
            return
        }

        startLocationInternal(context)
    }

    @JvmStatic
    @Synchronized
    fun stop() {
        val stoppedProvider = activeProviderCode
        usingGps = false
        hasGpsFix = false
        stopOrientationSensor()
        stopUpdates()
        handler?.removeCallbacksAndMessages(null)
        providerStateReceiver?.let { receiver ->
            runCatching { appContext?.unregisterReceiver(receiver) }
        }
        providerStateReceiver = null
        gnssCallback?.let { callback ->
            try { locationManager?.unregisterGnssStatusCallback(callback) } catch (_: SecurityException) {}
        }
        gnssCallback = null
        handlerThread?.quitSafely()
        handlerThread = null
        handler = null
        locationManager = null
        activeProviderCode = 0
        activeProviderName = null
        releaseForegroundObserver()
        dispatchNativeProviderStatus(if (stoppedProvider == 0) selectedProvider else stoppedProvider, 3, 0, 0, false)
    }

    @Synchronized
    private fun requestPermissionFromSettings() {
        val activity = hostActivity?.get()
        if (activity == null || activity.isFinishing || activity.isDestroyed) {
            Log.i("app.felrax", "Location enabled without permission; waiting for foreground activity")
            requestPermissionWhenResumed = true
            return
        }
        requestLocationPermission(activity)
    }

    private fun hasLocationPermission(context: Context): Boolean {
        val fine = context.checkSelfPermission(android.Manifest.permission.ACCESS_FINE_LOCATION) ==
                PackageManager.PERMISSION_GRANTED
        val coarse = context.checkSelfPermission(android.Manifest.permission.ACCESS_COARSE_LOCATION) ==
                PackageManager.PERMISSION_GRANTED
        return fine || coarse
    }

    private fun hasLocationPermission(): Boolean = appContext?.let(::hasLocationPermission) == true

    @Synchronized
    private fun startLocationInternal(ctx: Context) {
        appContext = ctx.applicationContext
        if (!enabled) {
            Log.w("app.felrax", "startLocationInternal skipped (disabled)")
            return
        }

        if (!hasLocationPermission(ctx)) {
            Log.w("app.felrax", "startLocationInternal skipped (location permission unavailable)")
            dispatchNativeProviderStatus(selectedProvider, 3, 0, 0, false)
            return
        }

        if (locationManager != null && handlerThread != null) {
            Log.w("app.felrax", "startLocationInternal skipped (already running)")
            if (isUiInteractive()) startOrientationSensor()
            return
        }

        Log.i("app.felrax", "Start location internal")
        screenInteractive = ctx.getSystemService(PowerManager::class.java)?.isInteractive ?: true
        observeForegroundState(ctx)
        locationManager = ctx.getSystemService(Context.LOCATION_SERVICE) as LocationManager
        registerProviderStateReceiver(appContext ?: ctx.applicationContext)
        handlerThread = HandlerThread("LocationThread")
        handlerThread!!.start()
        handler = Handler(handlerThread!!.looper)
        gnssCallback = object : GnssStatus.Callback() {
            override fun onStarted() {
                if (!usingGps) return
                Log.d("app.felrax", "GNSS listener started")
                dispatchNativeProviderStatus(GNSS_PROVIDER_ID, if (hasGpsFix) 2 else 1, 0, 0, true)
            }

            override fun onStopped() {
                if (!usingGps) return
                hasGpsFix = false
                Log.d("app.felrax", "GNSS listener stopped")
                dispatchNativeProviderStatus(
                    1,
                    1,
                    0,
                    0,
                    locationManager?.isProviderEnabled(LocationManager.GPS_PROVIDER) == true,
                )
            }

            override fun onSatelliteStatusChanged(status: GnssStatus) {
                if (!usingGps) return
                var used = 0
                for (index in 0 until status.satelliteCount) {
                    if (status.usedInFix(index)) used++
                }
                if (usingGps && used == 0) hasGpsFix = false
                dispatchNativeProviderStatus(
                    1,
                    if (hasGpsFix) 2 else 1,
                    used,
                    status.satelliteCount,
                    locationManager?.isProviderEnabled(LocationManager.GPS_PROVIDER) == true
                )
            }
        }
        try {
            locationManager?.registerGnssStatusCallback(gnssCallback!!, handler)
        } catch (error: SecurityException) {
            Log.w("app.felrax", "GNSS listener permission missing", error)
            dispatchNativeProviderStatus(GNSS_PROVIDER_ID, 0, 0, 0, false)
        }

        if (isUiInteractive()) startOrientationSensor()
        startSelectedProvider(fireLastKnown = true)
        reportProviderAvailability()
    }

    private fun startSelectedProvider(fireLastKnown: Boolean) {
        when (selectedProvider) {
            1 -> startGps(fireLastKnown)
            2 -> startNetwork(fireLastKnown)
            else -> {
                stopUpdates()
                usingGps = false
                hasGpsFix = false
                activeProviderCode = 0
                activeProviderName = null
            }
        }
    }

    private fun registerProviderStateReceiver(context: Context) {
        if (providerStateReceiver != null) return
        val receiver = object : BroadcastReceiver() {
            override fun onReceive(context: Context?, intent: Intent?) {
                when (intent?.action) {
                    Intent.ACTION_SCREEN_ON -> updateScreenInteractive(true)
                    Intent.ACTION_SCREEN_OFF -> updateScreenInteractive(false)
                    else -> reportProviderAvailability()
                }
            }
        }
        val filter = IntentFilter().apply {
            addAction(LocationManager.PROVIDERS_CHANGED_ACTION)
            addAction(LocationManager.MODE_CHANGED_ACTION)
            addAction(Intent.ACTION_SCREEN_ON)
            addAction(Intent.ACTION_SCREEN_OFF)
        }
        if (android.os.Build.VERSION.SDK_INT >= android.os.Build.VERSION_CODES.TIRAMISU) {
            context.registerReceiver(receiver, filter, Context.RECEIVER_NOT_EXPORTED)
        } else {
            @Suppress("DEPRECATION")
            context.registerReceiver(receiver, filter)
        }
        providerStateReceiver = receiver
    }

    @Synchronized
    private fun reportProviderAvailability() {
        val manager = locationManager ?: return
        for ((provider, code) in listOf(
            LocationManager.GPS_PROVIDER to 1,
            LocationManager.NETWORK_PROVIDER to 2,
        )) {
            val available = runCatching { manager.isProviderEnabled(provider) }.getOrDefault(false)
            dispatchNativeProviderStatus(code, 4, 0, 0, available)
        }
        startGpsRecoveryIfNeeded()
    }

    @Synchronized
    private fun restartSelectedProvider() {
        startSelectedProvider(fireLastKnown = true)
    }

    private fun startGps(fireLastKnown: Boolean = false) {
        startProvider(LocationManager.GPS_PROVIDER, fireLastKnown)
    }

    private fun startNetwork(fireLastKnown: Boolean = false) {
        startProvider(LocationManager.NETWORK_PROVIDER, fireLastKnown)
    }

    private fun startProvider(
        provider: String,
        fireLastKnown: Boolean = false,
    ) {
        stopUpdates()
        activeProviderName = provider
        activeProviderCode = providerCode(provider)
        usingGps = provider == LocationManager.GPS_PROVIDER
        hasGpsFix = false
        val providerCode = providerCode(provider)
        try {
            if (!hasLocationPermission()) {
                Log.w("app.felrax", "$provider provider skipped; location permission unavailable")
                dispatchNativeProviderStatus(providerCode, 0, 0, 0, false)
                return
            }
            if (locationManager?.isProviderEnabled(provider) != true) {
                Log.w("app.felrax", "$provider provider is disabled or unavailable")
                dispatchNativeProviderStatus(providerCode, 0, 0, 0, false)
                return
            }
            requestProviderUpdates(provider, acquisitionIntervalMs(), handlerThread!!.looper)
            startGpsRecoveryIfNeeded()
            dispatchNativeProviderStatus(providerCode, 1, 0, 0, true)
            if (fireLastKnown) {
                locationManager
                    ?.getLastKnownLocation(provider)
                    ?.takeIf { isFreshLastKnown(it) }
                    ?.let(::handleLocation)
            }
            Log.i(
                "app.felrax",
                "Using $provider provider, reportInterval=${intervalMs}ms acquisitionInterval=${acquisitionIntervalMs()}ms powerMode=$powerMode"
            )
        } catch (error: SecurityException) {
            usingGps = false
            Log.e("app.felrax", "$provider provider permission denied", error)
            dispatchNativeProviderStatus(providerCode, 0, 0, 0, false)
        } catch (error: Exception) {
            usingGps = false
            Log.e("app.felrax", "$provider provider unavailable", error)
            dispatchNativeProviderStatus(providerCode, 0, 0, 0, false)
        }
    }

    private fun observeForegroundState(ctx: Context) {
        if (lifecycleCallbacks != null) return
        val application = ctx.applicationContext as? Application ?: return
        val callbacks = object : Application.ActivityLifecycleCallbacks {
            override fun onActivityStarted(activity: Activity) {
                startedActivities++
                if (startedActivities == 1) setForegroundActive(true)
            }

            override fun onActivityStopped(activity: Activity) {
                startedActivities--
                if (startedActivities <= 0) {
                    startedActivities = 0
                    setForegroundActive(false)
                }
            }

            override fun onActivityCreated(activity: Activity, savedInstanceState: Bundle?) = Unit

            override fun onActivityResumed(activity: Activity) {
                if (!enabled) return
                if (!hasLocationPermission(activity)) {
                    if (locationManager != null || handlerThread != null) stop()
                    dispatchNativeProviderStatus(selectedProvider, 3, 0, 0, false)
                } else if (locationManager == null) {
                    Log.i("app.felrax", "Starting location provider after permission became available")
                    startLocationInternal(activity.applicationContext)
                }
            }

            override fun onActivityPaused(activity: Activity) = Unit

            override fun onActivitySaveInstanceState(activity: Activity, outState: Bundle) = Unit

            override fun onActivityDestroyed(activity: Activity) = Unit
        }
        application.registerActivityLifecycleCallbacks(callbacks)
        lifecycleCallbacks = callbacks
        seedForegroundState()
    }

    private fun seedForegroundState() {
        if (foregroundActive) return
        val info = ActivityManager.RunningAppProcessInfo()
        ActivityManager.getMyMemoryState(info)
        if (info.importance <= ActivityManager.RunningAppProcessInfo.IMPORTANCE_FOREGROUND) {
            startedActivities = 1
            setForegroundActive(true)
        }
    }

    private fun releaseForegroundObserver() {
        val callbacks = lifecycleCallbacks ?: return
        lifecycleCallbacks = null
        startedActivities = 0
        val application = appContext as? Application ?: return
        application.unregisterActivityLifecycleCallbacks(callbacks)
    }

    private fun stopUpdates() {
        requestGeneration++
        lastAcceptedLocation = null
        stopGpsRecovery()
        resetAdaptiveCadence()
        try { locationManager?.removeUpdates(this) } catch (_: SecurityException) {}
    }

    private fun requestProviderUpdates(provider: String, interval: Long, looper: Looper) {
        val manager = locationManager ?: return
        manager.requestLocationUpdates(provider, interval, 0f, this, looper)
        if (provider == LocationManager.GPS_PROVIDER) {
            nativeOnGnssAcquisitionInterval(interval)
        }
    }

    private fun acquisitionIntervalMs(): Long = when {
        powerMode == POWER_MODE_CONTINUOUS -> FAST_LOCATION_INTERVAL_MS
        powerMode == POWER_MODE_BATTERY_SAVER ->
            intervalMs.coerceAtLeast(BATTERY_SAVER_MIN_INTERVAL_MS)
        !isUiInteractive() -> intervalMs.coerceIn(
            ADAPTIVE_BACKGROUND_MIN_INTERVAL_MS,
            ADAPTIVE_BACKGROUND_MAX_INTERVAL_MS,
        )
        else -> adaptiveIntervalMs
    }

    private fun resetAdaptiveCadence() {
        adaptiveIntervalMs = FAST_LOCATION_INTERVAL_MS
        adaptiveReferenceLocation = null
        adaptiveStationarySinceMs = 0L
    }

    private fun updateAdaptiveCadence(location: Location) {
        if (powerMode != POWER_MODE_ADAPTIVE || !isUiInteractive()) return
        val now = SystemClock.elapsedRealtime()
        val previous = adaptiveReferenceLocation
        if (previous == null) {
            adaptiveReferenceLocation = location
            adaptiveStationarySinceMs = now
            return
        }
        val moved = previous.distanceTo(location) >= ADAPTIVE_MOVEMENT_METERS ||
            (location.hasSpeed() && location.speed >= 1.0f)
        if (moved) {
            adaptiveReferenceLocation = location
            adaptiveStationarySinceMs = now
            if (adaptiveIntervalMs != FAST_LOCATION_INTERVAL_MS) {
                adaptiveIntervalMs = FAST_LOCATION_INTERVAL_MS
                reRegisterContinuousProvider(location.provider ?: return, requestGeneration)
            }
            return
        }
        if (adaptiveStationarySinceMs == 0L) adaptiveStationarySinceMs = now
        val stationaryFor = now - adaptiveStationarySinceMs
        val target = when {
            stationaryFor >= ADAPTIVE_STATIONARY_AFTER_MS -> ADAPTIVE_STATIONARY_INTERVAL_MS
            stationaryFor >= ADAPTIVE_SETTLED_AFTER_MS -> ADAPTIVE_SETTLED_INTERVAL_MS
            else -> FAST_LOCATION_INTERVAL_MS
        }
        if (target != adaptiveIntervalMs) {
            adaptiveIntervalMs = target
            reRegisterContinuousProvider(location.provider ?: return, requestGeneration)
        }
    }

    private fun isUsableLocation(location: Location): Boolean {
        if (!location.latitude.isFinite() || !location.longitude.isFinite()) return false
        if (!location.accuracy.isFinite() || location.accuracy < 0f) return false
        if (location.elapsedRealtimeNanos > 0L) {
            val ageNs = SystemClock.elapsedRealtimeNanos() - location.elapsedRealtimeNanos
            if (ageNs < 0L || ageNs > 120_000_000_000L) return false
        } else if (location.time > 0L) {
            val ageMs = kotlin.math.abs(System.currentTimeMillis() - location.time)
            if (ageMs > 120_000L) return false
        }
        val maximumAccuracy =
            if (location.provider == LocationManager.GPS_PROVIDER) 1_000f else 5_000f
        if (location.accuracy > maximumAccuracy) return false
        val previous = lastAcceptedLocation ?: return true
        if (
            location.elapsedRealtimeNanos <= 0L ||
            previous.elapsedRealtimeNanos <= 0L ||
            location.elapsedRealtimeNanos < previous.elapsedRealtimeNanos
        ) return true
        val elapsedSeconds =
            (location.elapsedRealtimeNanos - previous.elapsedRealtimeNanos) / 1_000_000_000.0
        if (elapsedSeconds >= 120.0) return true
        val distance = previous.distanceTo(location).toDouble()
        val uncertainty = maxOf(previous.accuracy, location.accuracy, 5f).toDouble() * 3.0
        val movementBudget = 250.0 + elapsedSeconds * 100.0 + uncertainty
        return distance <= movementBudget
    }

    @Synchronized
    private fun reRegisterContinuousProvider(
        provider: String,
        generation: Long,
    ) {
        if (generation != requestGeneration || !enabled) return
        if (!hasLocationPermission()) {
            Log.w("app.felrax", "Location watchdog re-register skipped; permission unavailable")
            dispatchNativeProviderStatus(providerCode(provider), 0, 0, 0, false)
            return
        }
        try {
            locationManager?.removeUpdates(this)
            requestProviderUpdates(provider, acquisitionIntervalMs(), handlerThread!!.looper)
            startGpsRecoveryIfNeeded()
            Log.i("app.felrax", "Location provider re-registered provider=$provider")
        } catch (error: SecurityException) {
            Log.w("app.felrax", "Location permission unavailable while re-registering provider=$provider", error)
            dispatchNativeProviderStatus(providerCode(provider), 0, 0, 0, false)
        } catch (error: Exception) {
            Log.e("app.felrax", "Location watchdog re-register failed provider=$provider", error)
            handler?.postDelayed({ reRegisterContinuousProvider(provider, generation) }, 60_000L)
        }
    }

    private fun startOrientationSensor() {
        if (!isUiInteractive() || orientationListener != null) return
        val context = appContext ?: return
        val manager = context.getSystemService(Context.SENSOR_SERVICE) as? SensorManager ?: return
        val sensor = manager.getDefaultSensor(Sensor.TYPE_ROTATION_VECTOR)
            ?: manager.getDefaultSensor(Sensor.TYPE_GEOMAGNETIC_ROTATION_VECTOR)
            ?: run {
                Log.w("app.felrax", "No orientation sensor available")
                return
            }
        val listener = object : SensorEventListener {
            override fun onSensorChanged(event: SensorEvent) {
                updateHeading(event)
            }

            override fun onAccuracyChanged(sensor: Sensor, accuracy: Int) {
                orientationReliable = accuracy != SensorManager.SENSOR_STATUS_UNRELIABLE
            }
        }
        if (!manager.registerListener(listener, sensor, SensorManager.SENSOR_DELAY_GAME, handler)) {
            Log.w("app.felrax", "Unable to register orientation sensor")
            return
        }
        sensorManager = manager
        orientationListener = listener
        orientationReliable = true
        orientationDisplayRotation = displayRotation()
        val displays = context.getSystemService(Context.DISPLAY_SERVICE) as? DisplayManager
        val displayListener = object : DisplayManager.DisplayListener {
            override fun onDisplayAdded(displayId: Int) = Unit
            override fun onDisplayRemoved(displayId: Int) = Unit
            override fun onDisplayChanged(displayId: Int) {
                if (displayId != Display.DEFAULT_DISPLAY) return
                val nextRotation = displayRotation()
                if (nextRotation != orientationDisplayRotation) {
                    orientationDisplayRotation = nextRotation
                    resetHeadingFilter()
                }
            }
        }
        displays?.registerDisplayListener(displayListener, handler)
        orientationDisplayManager = displays
        orientationDisplayListener = displayListener
        resetHeadingFilter()
        Log.d("app.felrax", "Orientation sensor started type=${sensor.type}")
    }

    private fun resetHeadingFilter() {
        lastHeadingDeg = Double.NaN
        lastHeadingSentDeg = Double.NaN
        lastHeadingEmitElapsedMs = 0L
        lastHeadingUpdateElapsedMs = 0L
    }

    private fun stopOrientationSensor() {
        val listener = orientationListener ?: return
        sensorManager?.unregisterListener(listener)
        orientationListener = null
        sensorManager = null
        orientationDisplayListener?.let { orientationDisplayManager?.unregisterDisplayListener(it) }
        orientationDisplayListener = null
        orientationDisplayManager = null
        orientationReliable = true
        resetHeadingFilter()
        Log.d("app.felrax", "Orientation sensor stopped")
    }

    private fun updateHeading(event: SensorEvent) {
        if (!orientationReliable || event.values.size < 3) return
        val rotation = FloatArray(9)
        SensorManager.getRotationMatrixFromVector(rotation, event.values)
        val adjusted = FloatArray(9)
        val remapped = when (orientationDisplayRotation) {
            Surface.ROTATION_90 ->
                SensorManager.remapCoordinateSystem(
                    rotation,
                    SensorManager.AXIS_Y,
                    SensorManager.AXIS_MINUS_X,
                    adjusted,
                )
            Surface.ROTATION_180 ->
                SensorManager.remapCoordinateSystem(
                    rotation,
                    SensorManager.AXIS_MINUS_X,
                    SensorManager.AXIS_MINUS_Y,
                    adjusted,
                )
            Surface.ROTATION_270 ->
                SensorManager.remapCoordinateSystem(
                    rotation,
                    SensorManager.AXIS_MINUS_Y,
                    SensorManager.AXIS_X,
                    adjusted,
                )
            else -> {
                rotation.copyInto(adjusted)
                true
            }
        }
        if (!remapped) return
        val rawHeading = SensorHeading.degrees(adjusted, headingDeclinationDeg) ?: return
        val now = SystemClock.elapsedRealtime()
        val smoothedHeading = if (lastHeadingDeg.isNaN()) {
            rawHeading
        } else {
            val delta = ((rawHeading - lastHeadingDeg + 540.0) % 360.0) - 180.0
            val elapsedMs = (now - lastHeadingUpdateElapsedMs).coerceIn(1L, 250L)
            val maxStep = (HEADING_MAX_RATE_DEG_PER_SECOND * elapsedMs / 1000.0)
                .coerceIn(8.0, 45.0)
            normalizeHeading(lastHeadingDeg + delta.coerceIn(-maxStep, maxStep) * HEADING_FILTER_ALPHA)
        }
        lastHeadingUpdateElapsedMs = now
        val delta = if (lastHeadingSentDeg.isNaN()) {
            Double.MAX_VALUE
        } else {
            kotlin.math.abs(((smoothedHeading - lastHeadingSentDeg + 540.0) % 360.0) - 180.0)
        }
        if (
            now - lastHeadingEmitElapsedMs < HEADING_EMIT_INTERVAL_MS ||
            delta < HEADING_EMIT_DELTA_DEG
        ) {
            lastHeadingDeg = smoothedHeading
            return
        }
        lastHeadingDeg = smoothedHeading
        lastHeadingSentDeg = smoothedHeading
        lastHeadingEmitElapsedMs = now
        nativeOnHeadingChanged(smoothedHeading)
    }

    private fun displayRotation(): Int {
        val context = appContext ?: return Surface.ROTATION_0
        val displays = context.getSystemService(Context.DISPLAY_SERVICE) as? DisplayManager
        return displays?.getDisplay(Display.DEFAULT_DISPLAY)?.rotation ?: Surface.ROTATION_0
    }

    private fun normalizeHeading(value: Double): Double {
        val normalized = value % 360.0
        return if (normalized < 0.0) normalized + 360.0 else normalized
    }

    private fun providerCode(provider: String): Int =
        if (provider == LocationManager.GPS_PROVIDER) GNSS_PROVIDER_ID else NETWORK_PROVIDER_ID

    private fun startGpsRecoveryIfNeeded() {
        if (!enabled || !automaticProviderSelection ||
            activeProviderName != LocationManager.NETWORK_PROVIDER ||
            gpsProbeListener != null || gpsProbeTask != null
        ) return
        val manager = locationManager ?: return
        val looper = handlerThread?.looper ?: return
        if (!hasLocationPermission() || !manager.isProviderEnabled(LocationManager.GPS_PROVIDER)) return

        // A separate listener lets the probe stop without interrupting network fixes.
        val listener = object : LocationListenerCompat {
            override fun onLocationChanged(location: Location) {
                synchronized(LocationProvider) {
                    if (gpsProbeListener === this) handleGpsProbeFix(location)
                }
            }

            override fun onProviderDisabled(provider: String) {
                synchronized(LocationProvider) {
                    if (gpsProbeListener !== this) return
                    stopGpsRecovery()
                    dispatchNativeProviderStatus(GNSS_PROVIDER_ID, 4, 0, 0, false)
                }
            }
        }
        try {
            val request = LocationRequestCompat.Builder(AUTO_GNSS_PROBE_INTERVAL_MS)
                .setQuality(LocationRequestCompat.QUALITY_HIGH_ACCURACY)
                .setDurationMillis(GNSS_PROBE_WINDOW_MS)
                .build()
            LocationManagerCompat.requestLocationUpdates(
                manager, LocationManager.GPS_PROVIDER, request, listener, looper,
            )
            gpsProbeListener = listener
            scheduleGpsProbeTask(GNSS_PROBE_WINDOW_MS) {
                removeGpsProbeListener()
                scheduleGpsProbeTask(nextGpsProbeDelay()) { startGpsRecoveryIfNeeded() }
            }
        } catch (error: Exception) {
            Log.w("app.felrax", "Unable to start GNSS recovery probe", error)
            scheduleGpsProbeTask(nextGpsProbeDelay()) { startGpsRecoveryIfNeeded() }
        }
    }

    private fun scheduleGpsProbeTask(delayMs: Long, action: () -> Unit) {
        val locationHandler = handler ?: return
        val task = object : Runnable {
            override fun run() {
                synchronized(LocationProvider) {
                    if (gpsProbeTask !== this) return
                    gpsProbeTask = null
                    action()
                }
            }
        }
        gpsProbeTask = task
        locationHandler.postDelayed(task, delayMs)
    }

    private fun nextGpsProbeDelay(): Long {
        if (powerMode == POWER_MODE_CONTINUOUS ||
            (isUiInteractive() && powerMode == POWER_MODE_ADAPTIVE)
        ) return GNSS_PROBE_INTERACTIVE_RETRY_MS
        gpsProbeBackoffMs = if (gpsProbeBackoffMs == 0L) GNSS_PROBE_BACKGROUND_RETRY_MS
            else (gpsProbeBackoffMs * 2).coerceAtMost(GNSS_PROBE_MAX_RETRY_MS)
        return gpsProbeBackoffMs
    }

    private fun removeGpsProbeListener() {
        val listener = gpsProbeListener ?: return
        gpsProbeListener = null
        runCatching { locationManager?.removeUpdates(listener) }
            .onFailure { Log.w("app.felrax", "Unable to remove GNSS recovery probe", it) }
    }

    private fun stopGpsRecovery() {
        gpsProbeTask?.let { handler?.removeCallbacks(it) }
        gpsProbeTask = null
        removeGpsProbeListener()
        gpsProbeBackoffMs = 0L
        lastGpsProbeFix = null
    }

    private fun handleGpsProbeFix(location: Location) {
        if (!isFreshGpsProbeFix(location)) return
        val previous = lastGpsProbeFix
        val newer = when {
            previous == null -> true
            location.elapsedRealtimeNanos > 0L && previous.elapsedRealtimeNanos > 0L ->
                location.elapsedRealtimeNanos > previous.elapsedRealtimeNanos
            else -> location.time > previous.time
        }
        if (newer) {
            lastGpsProbeFix = Location(location)
            nativeOnGnssProbeFix()
        }
    }

    private fun isFreshGpsProbeFix(location: Location): Boolean {
        if (
            !location.latitude.isFinite() ||
            !location.longitude.isFinite() ||
            !location.accuracy.isFinite() ||
            location.accuracy < 0f ||
            location.accuracy > 1_000f
        ) {
            return false
        }
        if (location.elapsedRealtimeNanos > 0L) {
            val ageNs = SystemClock.elapsedRealtimeNanos() - location.elapsedRealtimeNanos
            return ageNs in 0L..(MAX_GNSS_PROBE_AGE_MS * 1_000_000L)
        }
        if (location.time <= 0L) return false
        return kotlin.math.abs(System.currentTimeMillis() - location.time) <= MAX_GNSS_PROBE_AGE_MS
    }

    private fun isFreshLastKnown(location: Location): Boolean {
        val elapsedNs = location.elapsedRealtimeNanos
        if (elapsedNs <= 0L) {
            Log.d("app.felrax", "Ignoring last-known $location without elapsed realtime")
            return false
        }
        val ageMs = ((SystemClock.elapsedRealtimeNanos() - elapsedNs) / 1_000_000L)
            .coerceAtLeast(0L)
        val maxAgeMs = MAX_LAST_KNOWN_AGE_MS
        if (ageMs > maxAgeMs) {
            Log.d(
                "app.felrax",
                "Ignoring stale last-known location age=${ageMs}ms max=${maxAgeMs}ms provider=${location.provider}"
            )
            return false
        }
        Log.d("app.felrax", "Using fresh last-known location age=${ageMs}ms provider=${location.provider}")
        return true
    }

    @Synchronized
    override fun onLocationChanged(location: Location) {
        handleLocation(location)
    }

    @Synchronized
    private fun handleLocation(location: Location) {
        val provider = location.provider ?: return
        val gpsFix = provider == LocationManager.GPS_PROVIDER
        if (provider != activeProviderName) {
            Log.d(
                "app.felrax",
                "Ignoring stale ${location.provider} location; activeProvider=$activeProviderName"
            )
            return
        }
        if (!isUsableLocation(location)) {
            Log.w(
                "app.felrax",
                "Ignoring poor or implausible $provider location accuracy=${location.accuracy}"
            )
            dispatchNativeProviderStatus(
                providerCode(provider),
                1,
                0,
                0,
                locationManager?.isProviderEnabled(provider) == true,
            )
            return
        }
        lastAcceptedLocation = Location(location)
        headingDeclinationDeg = GeomagneticField(
            location.latitude.toFloat(),
            location.longitude.toFloat(),
            if (location.hasAltitude()) location.altitude.toFloat() else 0f,
            System.currentTimeMillis(),
        ).declination.toDouble()
        if (gpsFix) {
            hasGpsFix = true
        }
        updateAdaptiveCadence(location)
        dispatchNativeLocationChanged(
            location.latitude,
            location.longitude,
            location.accuracy.toDouble(),
            if (location.hasAltitude()) location.altitude else Double.NaN,
            if (location.hasSpeed()) location.speed.toDouble() else -1.0,
            if (orientationListener == null && location.hasBearing()) {
                location.bearing.toDouble()
            } else {
                -1.0
            },
            if (gpsFix) GNSS_PROVIDER_ID else NETWORK_PROVIDER_ID,
            location.time / 1000L,
            location.elapsedRealtimeNanos
        )
        if (!gpsFix) {
            dispatchNativeProviderStatus(NETWORK_PROVIDER_ID, 2, 0, 0, true)
        }
    }

    @Synchronized
    override fun onProviderEnabled(provider: String) {
        Log.i("app.felrax", "Provider enabled: $provider")
        if (
            enabled &&
            provider == activeProviderName &&
            locationManager != null &&
            handlerThread != null
        ) {
            restartSelectedProvider()
        }
        val code = providerCode(provider)
        if (provider == activeProviderName) {
            dispatchNativeProviderStatus(code, if (provider == LocationManager.GPS_PROVIDER && hasGpsFix) 2 else 1, 0, 0, true)
        } else {
            dispatchNativeProviderStatus(code, 4, 0, 0, true)
            if (
                provider == LocationManager.GPS_PROVIDER &&
                activeProviderName == LocationManager.NETWORK_PROVIDER
            ) {
                startGpsRecoveryIfNeeded()
            }
        }
    }

    @Synchronized
    override fun onProviderDisabled(provider: String) {
        Log.i("app.felrax", "Provider disabled: $provider")
        if (provider == activeProviderName) {
            Log.w("app.felrax", "Active location provider disabled provider=$provider")
        }
        val code = providerCode(provider)
        if (provider == activeProviderName) {
            dispatchNativeProviderStatus(code, 0, 0, 0, false)
        } else {
            dispatchNativeProviderStatus(code, 4, 0, 0, false)
        }
        if (provider == LocationManager.GPS_PROVIDER) {
            hasGpsFix = false
            stopGpsRecovery()
        }
    }

    private fun dispatchNativeLocationChanged(
        latitude: Double,
        longitude: Double,
        accuracy: Double,
        altitude: Double,
        speed: Double,
        bearing: Double,
        provider: Int,
        timestamp: Long,
        elapsedRealtimeNs: Long
    ) {
        when (provider) {
            GNSS_PROVIDER_ID -> nativeOnGnssLocationChanged(
                latitude, longitude, accuracy, altitude, speed, bearing, timestamp, elapsedRealtimeNs
            )
            NETWORK_PROVIDER_ID -> nativeOnNetworkLocationChanged(
                latitude, longitude, accuracy, altitude, speed, bearing, timestamp, elapsedRealtimeNs
            )
        }
    }

    private fun dispatchNativeProviderStatus(
        provider: Int,
        state: Int,
        usedInFix: Int,
        satelliteCount: Int,
        providerEnabled: Boolean,
    ) {
        when (provider) {
            GNSS_PROVIDER_ID -> nativeOnGnssStatus(state, usedInFix, satelliteCount, providerEnabled)
            NETWORK_PROVIDER_ID -> nativeOnNetworkStatus(state, providerEnabled)
        }
    }

    @JvmStatic
    external fun nativeOnGnssLocationChanged(
        latitude: Double,
        longitude: Double,
        accuracy: Double,
        altitude: Double,
        speed: Double,
        bearing: Double,
        timestamp: Long,
        elapsedRealtimeNs: Long,
    )

    @JvmStatic
    external fun nativeOnNetworkLocationChanged(
        latitude: Double,
        longitude: Double,
        accuracy: Double,
        altitude: Double,
        speed: Double,
        bearing: Double,
        timestamp: Long,
        elapsedRealtimeNs: Long,
    )

    @JvmStatic
    external fun nativeOnHeadingChanged(headingDeg: Double)

    @JvmStatic
    external fun nativeOnGnssAcquisitionInterval(intervalMs: Long)

    @JvmStatic
    external fun nativeOnGnssProbeFix()

    @JvmStatic
    external fun nativeOnGnssStatus(
        state: Int,
        usedInFix: Int,
        satelliteCount: Int,
        providerEnabled: Boolean,
    )

    @JvmStatic
    external fun nativeOnNetworkStatus(state: Int, providerEnabled: Boolean)

    @JvmStatic
    external fun nativeOnPermissionDenied(): Boolean

    @JvmStatic
    external fun nativeOnStopSharingRequested(): Boolean
}

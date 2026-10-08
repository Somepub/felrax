package ee.felrax.runtime

import android.app.Activity
import android.app.ActivityManager
import android.app.Application
import android.content.Context
import android.content.pm.PackageManager
import android.location.Location
import android.location.LocationManager
import android.location.GnssStatus
import android.hardware.Sensor
import android.hardware.SensorEvent
import android.hardware.SensorEventListener
import android.hardware.SensorManager
import android.os.Handler
import android.os.HandlerThread
import android.os.Bundle
import android.os.Looper
import android.os.CancellationSignal
import android.os.SystemClock
import android.util.Log
import android.view.Surface
import androidx.core.location.LocationListenerCompat
import androidx.core.location.LocationManagerCompat
import androidx.core.util.Consumer
import java.util.concurrent.Executor

object LocationProvider : LocationListenerCompat {

    init {
        System.loadLibrary("felrax_android")
    }

    private var locationManager: LocationManager? = null
    private var handlerThread: HandlerThread? = null
    private var handler: Handler? = null
    private var gnssCallback: GnssStatus.Callback? = null
    private var scheduledRequest: Runnable? = null
    private var requestTimeout: Runnable? = null
    private var singleFixCancellation: CancellationSignal? = null
    private var startupWarmupTimeout: Runnable? = null
    private var providerWatchdog: Runnable? = null
    private var lifecycleCallbacks: Application.ActivityLifecycleCallbacks? = null
    private var startedActivities = 0
    private var permissionRetry: Runnable? = null
    private var permissionRetryCount = 0
    private var requestGeneration = 0L
    private var dutyCycled = false
    private var activeProviderCode = 0
    private var lastFixElapsedMs = 0L
    private var lastAcceptedLocation: Location? = null
    private var nextSingleFixAtElapsedMs = 0L
    private var requestStartElapsedNs = 0L
    private var sensorManager: SensorManager? = null
    private var orientationListener: SensorEventListener? = null
    private var orientationReliable = true
    private var orientationDisplayRotation = Surface.ROTATION_0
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
    private var adaptiveIntervalMs = FOREGROUND_LOCATION_INTERVAL_MS
    private var adaptiveReferenceLocation: Location? = null
    private var adaptiveStationarySinceMs = 0L
    @Volatile
    private var selectedProvider = 1

    @Volatile
    private var foregroundActive = false

    private const val PERMISSION_CHECK_INTERVAL_MS = 500L
    private const val MAX_PERMISSION_RETRIES = 120
    private const val DUTY_CYCLE_THRESHOLD_MS = 30_000L
    private const val SINGLE_FIX_TIMEOUT_MS = 30_000L
    private const val MAX_LAST_KNOWN_AGE_MS = 30_000L
    private const val STARTUP_WARMUP_MS = 60_000L
    private const val STARTUP_ACQUISITION_INTERVAL_MS = 1_000L
    private const val STARTUP_RETRY_INTERVAL_MS = 15_000L
    private const val CONTINUOUS_WATCHDOG_MIN_MS = 15_000L
    private const val CONTINUOUS_WATCHDOG_MAX_MS = 120_000L
    private const val COLD_ACQUISITION_GRACE_MS = 180_000L
    private const val FOREGROUND_LOCATION_INTERVAL_MS = 1_000L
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
    fun configure(value: Boolean, ms: Long, provider: Int, mode: Int) {
        val nextIntervalMs = ms.coerceAtLeast(100L)
        val nextPowerMode = mode.coerceIn(POWER_MODE_ADAPTIVE, POWER_MODE_CONTINUOUS)
        val changed = enabled != value ||
            intervalMs != nextIntervalMs ||
            selectedProvider != provider ||
            powerMode != nextPowerMode
        enabled = value
        intervalMs = nextIntervalMs
        selectedProvider = provider
        powerMode = nextPowerMode
        resetAdaptiveCadence()
        if (!changed) {
            if (enabled && locationManager == null) {
                appContext?.let { startLocationInternal(it) }
            }
            return
        }
        Log.i(
            "ee.felrax.android",
            "Location configured enabled=$value reportInterval=${intervalMs}ms provider=$provider powerMode=$powerMode"
        )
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
        foregroundActive = active
        resetAdaptiveCadence()
        if (active) {
            startOrientationSensor()
        } else {
            stopOrientationSensor()
        }
        if (enabled && locationManager != null && handlerThread != null) {
            Log.i(
                "ee.felrax.android",
                "Location foreground mode active=$active acquisitionInterval=${acquisitionIntervalMs()}ms",
            )
            restartSelectedProvider()
        }
    }

    @JvmStatic
    fun start(activity: Activity) {
        activity.runOnUiThread {
            if (!hasLocationPermission(activity)) {
                activity.requestPermissions(
                    arrayOf(
                        android.Manifest.permission.ACCESS_FINE_LOCATION,
                        android.Manifest.permission.ACCESS_COARSE_LOCATION,
                    ),
                    1001
                )
                Log.i("ee.felrax.android", "Requested location permission")
                waitForPermission(activity)
                return@runOnUiThread
            }
            startLocationInternal(activity)
        }
    }

    @JvmStatic
    @Synchronized
    fun startFromContext(ctx: Context) {
        val hasFine =
            ctx.checkSelfPermission(android.Manifest.permission.ACCESS_FINE_LOCATION) ==
                    PackageManager.PERMISSION_GRANTED

        val hasCoarse =
            ctx.checkSelfPermission(android.Manifest.permission.ACCESS_COARSE_LOCATION) ==
                    PackageManager.PERMISSION_GRANTED

        if (!hasFine && !hasCoarse) {
            Log.w("ee.felrax.android", "Location permission not granted; not starting")
            return
        }

        startLocationInternal(ctx)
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
        permissionRetry?.let { mainHandler.removeCallbacks(it) }
        permissionRetry = null
        permissionRetryCount = 0
        gnssCallback?.let { callback ->
            try { locationManager?.unregisterGnssStatusCallback(callback) } catch (_: SecurityException) {}
        }
        gnssCallback = null
        handlerThread?.quitSafely()
        handlerThread = null
        handler = null
        locationManager = null
        activeProviderCode = 0
        releaseForegroundObserver()
        nativeOnGnssStatus(if (stoppedProvider == 0) selectedProvider else stoppedProvider, 3, 0, 0, false)
    }

    private fun waitForPermission(activity: Activity) {
        permissionRetry?.let { mainHandler.removeCallbacks(it) }
        permissionRetryCount = 0
        val retry = object : Runnable {
            override fun run() {
                if (activity.isFinishing || activity.isDestroyed) {
                    permissionRetry = null
                    return
                }
                if (hasLocationPermission(activity)) {
                    permissionRetry = null
                    Log.i("ee.felrax.android", "Permission granted")
                    startLocationInternal(activity)
                    return
                }
                permissionRetryCount++
                if (permissionRetryCount >= MAX_PERMISSION_RETRIES) {
                    permissionRetry = null
                    Log.w("ee.felrax.android", "Location permission still unavailable after retry window")
                    return
                }
                mainHandler.postDelayed(this, PERMISSION_CHECK_INTERVAL_MS)
            }
        }
        permissionRetry = retry
        mainHandler.postDelayed(retry, PERMISSION_CHECK_INTERVAL_MS)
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
            Log.w("ee.felrax.android", "startLocationInternal skipped (disabled)")
            return
        }

        if (!hasLocationPermission(ctx)) {
            Log.w("ee.felrax.android", "startLocationInternal skipped (location permission unavailable)")
            nativeOnGnssStatus(selectedProvider, 0, 0, 0, false)
            return
        }

        if (locationManager != null && handlerThread != null) {
            Log.w("ee.felrax.android", "startLocationInternal skipped (already running)")
            if (foregroundActive) startOrientationSensor()
            return
        }

        Log.i("ee.felrax.android", "Start location internal")
        observeForegroundState(ctx)
        locationManager = ctx.getSystemService(Context.LOCATION_SERVICE) as LocationManager
        handlerThread = HandlerThread("LocationThread")
        handlerThread!!.start()
        handler = Handler(handlerThread!!.looper)
        gnssCallback = object : GnssStatus.Callback() {
            override fun onStarted() {
                if (!usingGps) return
                Log.d("ee.felrax.android", "GNSS listener started")
                nativeOnGnssStatus(1, if (hasGpsFix) 2 else 1, 0, 0, true)
            }

            override fun onStopped() {
                if (!usingGps) return
                hasGpsFix = false
                Log.d("ee.felrax.android", "GNSS listener stopped")
            }

            override fun onSatelliteStatusChanged(status: GnssStatus) {
                if (!usingGps) return
                var used = 0
                for (index in 0 until status.satelliteCount) {
                    if (status.usedInFix(index)) used++
                }
                nativeOnGnssStatus(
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
            Log.w("ee.felrax.android", "GNSS listener permission missing", error)
            nativeOnGnssStatus(1, 0, 0, 0, false)
        }

        if (foregroundActive) startOrientationSensor()
        startSelectedProvider(fireLastKnown = true)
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
            }
        }
    }

    @Synchronized
    private fun restartSelectedProvider() {
        stopUpdates()
        startSelectedProvider(fireLastKnown = true)
    }

    private fun startGps(fireLastKnown: Boolean = false) {
        usingGps = false
        hasGpsFix = false
        stopUpdates()
        usingGps = true
        activeProviderCode = 1
        requestStartElapsedNs = SystemClock.elapsedRealtimeNanos()
        try {
            if (!hasLocationPermission()) {
                usingGps = false
                Log.w("ee.felrax.android", "GPS provider skipped; location permission unavailable")
                nativeOnGnssStatus(1, 0, 0, 0, false)
                return
            }
            if (locationManager?.isProviderEnabled(LocationManager.GPS_PROVIDER) != true) {
                usingGps = false
                Log.w("ee.felrax.android", "GPS provider is disabled")
                nativeOnGnssStatus(1, 0, 0, 0, false)
                return
            }
            if (usesDutyCycle()) {
                startDutyCycledProvider(LocationManager.GPS_PROVIDER)
            } else {
                locationManager?.requestLocationUpdates(
                    LocationManager.GPS_PROVIDER,
                    startupIntervalMs(),
                    startupDistanceMeters(),
                    this,
                    handlerThread!!.looper
                )
            }
            scheduleStartupWarmup(LocationManager.GPS_PROVIDER, requestGeneration)
            lastFixElapsedMs = SystemClock.elapsedRealtime()
            scheduleProviderWatchdog(LocationManager.GPS_PROVIDER, requestGeneration)
            nativeOnGnssStatus(1, 1, 0, 0, true)
            if (fireLastKnown) {
                locationManager
                    ?.getLastKnownLocation(LocationManager.GPS_PROVIDER)
                    ?.takeIf { isFreshLastKnown(it) }
                    ?.let { handleLocation(it, allowBeforeRequest = true) }
            }
            Log.i(
                "ee.felrax.android",
                "Using GPS provider, reportInterval=${intervalMs}ms acquisitionInterval=${acquisitionIntervalMs()}ms powerMode=$powerMode dutyCycled=$dutyCycled warmup=$startupWarmup"
            )
        } catch (e: SecurityException) {
            usingGps = false
            Log.e("ee.felrax.android", "GPS provider permission denied", e)
            nativeOnGnssStatus(1, 0, 0, 0, false)
        } catch (e: Exception) {
            usingGps = false
            Log.e("ee.felrax.android", "GPS provider unavailable", e)
            nativeOnGnssStatus(1, 0, 0, 0, false)
        }
    }

    private fun startNetwork(fireLastKnown: Boolean = false) {
        usingGps = false
        hasGpsFix = false
        stopUpdates()
        activeProviderCode = 2
        requestStartElapsedNs = SystemClock.elapsedRealtimeNanos()
        try {
            if (!hasLocationPermission()) {
                Log.w("ee.felrax.android", "Network provider skipped; location permission unavailable")
                nativeOnGnssStatus(2, 0, 0, 0, false)
                return
            }
            if (locationManager?.isProviderEnabled(LocationManager.NETWORK_PROVIDER) != true) {
                Log.w("ee.felrax.android", "Network location provider is disabled")
                nativeOnGnssStatus(2, 0, 0, 0, false)
                return
            }
            if (usesDutyCycle()) {
                startDutyCycledProvider(LocationManager.NETWORK_PROVIDER)
            } else {
                locationManager?.requestLocationUpdates(
                    LocationManager.NETWORK_PROVIDER,
                    startupIntervalMs(),
                    startupDistanceMeters(),
                    this,
                    handlerThread!!.looper
                )
            }
            scheduleStartupWarmup(LocationManager.NETWORK_PROVIDER, requestGeneration)
            lastFixElapsedMs = SystemClock.elapsedRealtime()
            scheduleProviderWatchdog(LocationManager.NETWORK_PROVIDER, requestGeneration)
            if (fireLastKnown) {
                locationManager
                    ?.getLastKnownLocation(LocationManager.NETWORK_PROVIDER)
                    ?.takeIf { isFreshLastKnown(it) }
                    ?.let { handleLocation(it, allowBeforeRequest = true) }
            }
            Log.i(
                "ee.felrax.android",
                "Using NETWORK provider, reportInterval=${intervalMs}ms acquisitionInterval=${acquisitionIntervalMs()}ms powerMode=$powerMode dutyCycled=$dutyCycled warmup=$startupWarmup"
            )
            nativeOnGnssStatus(2, 1, 0, 0, true)
        } catch (e: SecurityException) {
            Log.e("ee.felrax.android", "Network provider permission denied", e)
            nativeOnGnssStatus(2, 0, 0, 0, false)
        } catch (e: Exception) {
            Log.e("ee.felrax.android", "Network location provider unavailable", e)
            nativeOnGnssStatus(2, 0, 0, 0, false)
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

            override fun onActivityResumed(activity: Activity) = Unit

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
        dutyCycled = false
        singleFixCancellation?.cancel()
        singleFixCancellation = null
        scheduledRequest?.let { handler?.removeCallbacks(it) }
        requestTimeout?.let { handler?.removeCallbacks(it) }
        startupWarmupTimeout?.let { handler?.removeCallbacks(it) }
        providerWatchdog?.let { handler?.removeCallbacks(it) }
        scheduledRequest = null
        requestTimeout = null
        startupWarmupTimeout = null
        providerWatchdog = null
        startupWarmup = false
        lastFixElapsedMs = 0L
        lastAcceptedLocation = null
        nextSingleFixAtElapsedMs = 0L
        requestStartElapsedNs = 0L
        resetAdaptiveCadence()
        try { locationManager?.removeUpdates(this) } catch (_: SecurityException) {}
    }

    @Volatile
    private var startupWarmup = false

    private fun startupIntervalMs(): Long {
        startupWarmup = true
        return STARTUP_ACQUISITION_INTERVAL_MS
    }

    private fun startupDistanceMeters(): Float = 0f

    private fun scheduleStartupWarmup(provider: String, generation: Long) {
        if (!startupWarmup || dutyCycled) return
        val timeout = Runnable {
            if (generation != requestGeneration || !startupWarmup || !enabled) return@Runnable
            finishStartupWarmup(provider)
        }
        startupWarmupTimeout = timeout
        handler?.postDelayed(timeout, STARTUP_WARMUP_MS)
    }

    private fun finishStartupWarmup(provider: String) {
        if (!startupWarmup || dutyCycled) return
        if (!hasLocationPermission()) {
            Log.w("ee.felrax.android", "Unable to finish location warm-up; permission unavailable")
            nativeOnGnssStatus(providerCode(provider), 0, 0, 0, false)
            return
        }
        startupWarmup = false
        startupWarmupTimeout?.let { handler?.removeCallbacks(it) }
        startupWarmupTimeout = null
        try { locationManager?.removeUpdates(this) } catch (_: SecurityException) {}
        val looper = handlerThread?.looper ?: return
        try {
            locationManager?.requestLocationUpdates(
                provider,
                acquisitionIntervalMs(),
                0f,
                this,
                looper
            )
            scheduleProviderWatchdog(provider, requestGeneration)
            Log.d(
                "ee.felrax.android",
                "Startup location warm-up complete provider=$provider reportInterval=${intervalMs}ms acquisitionInterval=${acquisitionIntervalMs()}ms"
            )
        } catch (error: SecurityException) {
            Log.w("ee.felrax.android", "Location permission unavailable while restoring normal cadence", error)
            nativeOnGnssStatus(providerCode(provider), 0, 0, 0, false)
        } catch (error: Exception) {
            Log.w("ee.felrax.android", "Unable to restore normal location cadence", error)
        }
    }

    private fun acquisitionIntervalMs(): Long = when {
        powerMode == POWER_MODE_CONTINUOUS -> FOREGROUND_LOCATION_INTERVAL_MS
        !foregroundActive -> intervalMs.coerceAtLeast(DUTY_CYCLE_THRESHOLD_MS)
        powerMode == POWER_MODE_BATTERY_SAVER ->
            intervalMs.coerceAtLeast(BATTERY_SAVER_MIN_INTERVAL_MS)
        else -> adaptiveIntervalMs
    }

    private fun usesDutyCycle(): Boolean = powerMode != POWER_MODE_CONTINUOUS && !foregroundActive

    private fun resetAdaptiveCadence() {
        adaptiveIntervalMs = FOREGROUND_LOCATION_INTERVAL_MS
        adaptiveReferenceLocation = null
        adaptiveStationarySinceMs = 0L
    }

    private fun updateAdaptiveCadence(location: Location) {
        if (
            powerMode != POWER_MODE_ADAPTIVE ||
            !foregroundActive ||
            dutyCycled ||
            startupWarmup
        ) {
            return
        }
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
            if (adaptiveIntervalMs != FOREGROUND_LOCATION_INTERVAL_MS) {
                adaptiveIntervalMs = FOREGROUND_LOCATION_INTERVAL_MS
                reRegisterContinuousProvider(location.provider ?: return, requestGeneration)
            }
            return
        }
        if (adaptiveStationarySinceMs == 0L) adaptiveStationarySinceMs = now
        val stationaryFor = now - adaptiveStationarySinceMs
        val target = when {
            stationaryFor >= ADAPTIVE_STATIONARY_AFTER_MS -> ADAPTIVE_STATIONARY_INTERVAL_MS
            stationaryFor >= ADAPTIVE_SETTLED_AFTER_MS -> ADAPTIVE_SETTLED_INTERVAL_MS
            else -> FOREGROUND_LOCATION_INTERVAL_MS
        }
        if (target != adaptiveIntervalMs) {
            adaptiveIntervalMs = target
            reRegisterContinuousProvider(location.provider ?: return, requestGeneration)
        }
    }

    private fun startDutyCycledProvider(provider: String) {
        dutyCycled = true
        startupWarmup = true
        nextSingleFixAtElapsedMs = SystemClock.elapsedRealtime()
        scheduleDutyCycleWarmup(requestGeneration)
        requestSingleFix(provider, requestGeneration)
    }

    private fun scheduleDutyCycleWarmup(generation: Long) {
        val timeout = Runnable {
            if (generation != requestGeneration || !startupWarmup || !enabled) return@Runnable
            startupWarmup = false
            startupWarmupTimeout = null
            Log.d("ee.felrax.android", "Duty-cycle location warm-up timeout; restoring interval=${intervalMs}ms")
        }
        startupWarmupTimeout = timeout
        handler?.postDelayed(timeout, STARTUP_WARMUP_MS)
    }

    private fun requestSingleFix(provider: String, generation: Long) {
        if (
            generation != requestGeneration ||
            !enabled ||
            providerCode(provider) != activeProviderCode
        ) {
            return
        }
        val now = SystemClock.elapsedRealtime()
        if (nextSingleFixAtElapsedMs > now) {
            scheduleNextSingleFix(provider, generation)
            return
        }
        val retryInterval = if (startupWarmup) STARTUP_RETRY_INTERVAL_MS else acquisitionIntervalMs()
        nextSingleFixAtElapsedMs = now + retryInterval
        val manager = locationManager ?: return
        val locationHandler = handler ?: return
        if (!hasLocationPermission()) {
            Log.w("ee.felrax.android", "Single location request skipped; permission unavailable")
            nativeOnGnssStatus(providerCode(provider), 0, 0, 0, false)
            scheduleNextSingleFix(provider, generation)
            return
        }
        singleFixCancellation?.cancel()
        val cancellation = CancellationSignal()
        singleFixCancellation = cancellation
        val timeout = Runnable {
            if (generation != requestGeneration) return@Runnable
            cancellation.cancel()
            if (singleFixCancellation === cancellation) singleFixCancellation = null
            scheduleNextSingleFix(provider, generation)
        }
        requestTimeout?.let { locationHandler.removeCallbacks(it) }
        requestTimeout = timeout
        locationHandler.postDelayed(
            timeout,
            SINGLE_FIX_TIMEOUT_MS,
        )
        try {
            LocationManagerCompat.getCurrentLocation(
                manager,
                provider,
                cancellation,
                Executor { command -> locationHandler.post(command) },
                Consumer { location ->
                    if (generation != requestGeneration) return@Consumer
                    requestTimeout?.let { locationHandler.removeCallbacks(it) }
                    requestTimeout = null
                    if (singleFixCancellation === cancellation) singleFixCancellation = null
                    if (location != null) handleLocation(location, allowBeforeRequest = false)
                    if (dutyCycled) scheduleNextSingleFix(provider, generation)
                },
            )
        } catch (error: SecurityException) {
            requestTimeout?.let { locationHandler.removeCallbacks(it) }
            requestTimeout = null
            if (singleFixCancellation === cancellation) singleFixCancellation = null
            Log.e("ee.felrax.android", "Single location request permission denied provider=$provider", error)
            nativeOnGnssStatus(providerCode(provider), 0, 0, 0, false)
            scheduleNextSingleFix(provider, generation)
        } catch (error: Exception) {
            requestTimeout?.let { locationHandler.removeCallbacks(it) }
            requestTimeout = null
            if (singleFixCancellation === cancellation) singleFixCancellation = null
            Log.e("ee.felrax.android", "Single location request failed provider=$provider", error)
            scheduleNextSingleFix(provider, generation)
        }
    }

    private fun scheduleNextSingleFix(provider: String, generation: Long) {
        if (generation != requestGeneration || !enabled) return
        scheduledRequest?.let { handler?.removeCallbacks(it) }
        val request = Runnable { requestSingleFix(provider, generation) }
        scheduledRequest = request
        val delay = (nextSingleFixAtElapsedMs - SystemClock.elapsedRealtime()).coerceAtLeast(0L)
        handler?.postDelayed(request, delay)
    }

    private fun isUsableLocation(location: Location): Boolean {
        if (!location.latitude.isFinite() || !location.longitude.isFinite()) return false
        if (!location.accuracy.isFinite() || location.accuracy < 0f) return false
        if (location.time > 0L) {
            val ageMs = kotlin.math.abs(System.currentTimeMillis() - location.time)
            if (ageMs > 120_000L) return false
        }
        val maximumAccuracy =
            if (location.provider == LocationManager.NETWORK_PROVIDER) 5_000f else 1_000f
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

    private fun scheduleProviderWatchdog(provider: String, generation: Long) {
        if (dutyCycled || !enabled || generation != requestGeneration) return
        providerWatchdog?.let { handler?.removeCallbacks(it) }
        val watchdogDelay = (acquisitionIntervalMs() * 2L)
            .coerceIn(CONTINUOUS_WATCHDOG_MIN_MS, CONTINUOUS_WATCHDOG_MAX_MS)
        val watchdog = Runnable {
            if (
                generation != requestGeneration ||
                !enabled ||
                dutyCycled ||
                providerCode(provider) != activeProviderCode
            ) return@Runnable
            val age = if (lastFixElapsedMs == 0L) {
                Long.MAX_VALUE
            } else {
                (SystemClock.elapsedRealtime() - lastFixElapsedMs).coerceAtLeast(0L)
            }

            val acquiring = lastAcceptedLocation == null
            val threshold = if (acquiring) COLD_ACQUISITION_GRACE_MS else watchdogDelay
            if (age >= threshold) {
                Log.w(
                    "ee.felrax.android",
                    "Location callback watchdog expired provider=$provider ageMs=$age acquiring=$acquiring; re-registering"
                )
                nativeOnGnssStatus(providerCode(provider), 1, 0, 0, true)
                reRegisterContinuousProvider(provider, generation)
            } else {
                if (acquiring) {
                    Log.d(
                        "ee.felrax.android",
                        "Location watchdog holding provider=$provider ageMs=$age; still acquiring the first fix"
                    )
                }
                scheduleProviderWatchdog(provider, generation)
            }
        }
        providerWatchdog = watchdog
        handler?.postDelayed(watchdog, watchdogDelay)
    }

    private fun reRegisterContinuousProvider(provider: String, generation: Long) {
        if (generation != requestGeneration || !enabled || dutyCycled) return
        if (!hasLocationPermission()) {
            Log.w("ee.felrax.android", "Location watchdog re-register skipped; permission unavailable")
            nativeOnGnssStatus(providerCode(provider), 0, 0, 0, false)
            return
        }
        try {
            locationManager?.removeUpdates(this)
            locationManager?.requestLocationUpdates(
                provider,
                if (startupWarmup) STARTUP_ACQUISITION_INTERVAL_MS else acquisitionIntervalMs(),
                0f,
                this,
                handlerThread!!.looper
            )
            lastFixElapsedMs = SystemClock.elapsedRealtime()
            scheduleProviderWatchdog(provider, generation)
            Log.i("ee.felrax.android", "Location callback watchdog re-registered provider=$provider")
        } catch (error: SecurityException) {
            Log.w("ee.felrax.android", "Location permission unavailable while re-registering provider=$provider", error)
            nativeOnGnssStatus(providerCode(provider), 0, 0, 0, false)
        } catch (error: Exception) {
            Log.e("ee.felrax.android", "Location watchdog re-register failed provider=$provider", error)
            handler?.postDelayed(
                { reRegisterContinuousProvider(provider, generation) },
                CONTINUOUS_WATCHDOG_MIN_MS
            )
        }
    }

    private fun startOrientationSensor() {
        if (!foregroundActive || orientationListener != null) return
        val context = appContext ?: return
        val manager = context.getSystemService(Context.SENSOR_SERVICE) as? SensorManager ?: return
        val sensor = manager.getDefaultSensor(Sensor.TYPE_ROTATION_VECTOR)
            ?: manager.getDefaultSensor(Sensor.TYPE_GEOMAGNETIC_ROTATION_VECTOR)
            ?: run {
                Log.w("ee.felrax.android", "No orientation sensor available")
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
            Log.w("ee.felrax.android", "Unable to register orientation sensor")
            return
        }
        sensorManager = manager
        orientationListener = listener
        orientationReliable = true
        orientationDisplayRotation = displayRotation()
        lastHeadingDeg = Double.NaN
        lastHeadingSentDeg = Double.NaN
        lastHeadingEmitElapsedMs = 0L
        lastHeadingUpdateElapsedMs = 0L
        Log.d("ee.felrax.android", "Orientation sensor started type=${sensor.type}")
    }

    private fun stopOrientationSensor() {
        val listener = orientationListener ?: return
        sensorManager?.unregisterListener(listener)
        orientationListener = null
        sensorManager = null
        orientationReliable = true
        lastHeadingDeg = Double.NaN
        lastHeadingSentDeg = Double.NaN
        lastHeadingEmitElapsedMs = 0L
        lastHeadingUpdateElapsedMs = 0L
        Log.d("ee.felrax.android", "Orientation sensor stopped")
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
        val orientation = FloatArray(3)
        SensorManager.getOrientation(adjusted, orientation)
        val rawHeading = normalizeHeading(Math.toDegrees(orientation[0].toDouble()))
        if (!rawHeading.isFinite()) return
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
        return runCatching {
            if (android.os.Build.VERSION.SDK_INT >= android.os.Build.VERSION_CODES.R) {
                context.display?.rotation ?: Surface.ROTATION_0
            } else {
                legacyDisplayRotation(context)
            }
        }.getOrDefault(Surface.ROTATION_0)
    }

    @Suppress("DEPRECATION")
    private fun legacyDisplayRotation(context: Context): Int =
        (context.getSystemService(Context.WINDOW_SERVICE) as? android.view.WindowManager)
            ?.defaultDisplay
            ?.rotation ?: Surface.ROTATION_0

    private fun normalizeHeading(value: Double): Double {
        val normalized = value % 360.0
        return if (normalized < 0.0) normalized + 360.0 else normalized
    }

    private fun providerCode(provider: String): Int =
        if (provider == LocationManager.GPS_PROVIDER) 1 else 2

    private fun isFreshLastKnown(location: Location): Boolean {
        val elapsedNs = location.elapsedRealtimeNanos
        if (elapsedNs <= 0L) {
            Log.d("ee.felrax.android", "Ignoring last-known $location without elapsed realtime")
            return false
        }
        val ageMs = ((SystemClock.elapsedRealtimeNanos() - elapsedNs) / 1_000_000L)
            .coerceAtLeast(0L)
        val maxAgeMs = MAX_LAST_KNOWN_AGE_MS
        if (ageMs > maxAgeMs) {
            Log.d(
                "ee.felrax.android",
                "Ignoring stale last-known location age=${ageMs}ms max=${maxAgeMs}ms provider=${location.provider}"
            )
            return false
        }
        Log.d("ee.felrax.android", "Using fresh last-known location age=${ageMs}ms provider=${location.provider}")
        return true
    }

    @Synchronized
    override fun onLocationChanged(location: Location) {
        handleLocation(location, allowBeforeRequest = false)
    }

    @Synchronized
    private fun handleLocation(location: Location, allowBeforeRequest: Boolean) {
        val provider = location.provider ?: return
        val gpsFix = provider == LocationManager.GPS_PROVIDER
        val expectedGps = selectedProvider == 1
        if (gpsFix != expectedGps) {
            Log.d(
                "ee.felrax.android",
                "Ignoring stale ${location.provider} location; selectedProvider=$selectedProvider"
            )
            return
        }
        if (!allowBeforeRequest && requestStartElapsedNs > 0L) {
            val locationElapsedNs = location.elapsedRealtimeNanos
            if (locationElapsedNs > 0L && locationElapsedNs < requestStartElapsedNs) {
                Log.d(
                    "ee.felrax.android",
                    "Ignoring stale $provider location from previous request generation"
                )
                return
            }
        }
        if (!isUsableLocation(location)) {
            Log.w(
                "ee.felrax.android",
                "Ignoring poor or implausible $provider location accuracy=${location.accuracy}"
            )
            if (dutyCycled) {
                requestTimeout?.let { handler?.removeCallbacks(it) }
                requestTimeout = null
                scheduleNextSingleFix(provider, requestGeneration)
            }
            nativeOnGnssStatus(
                providerCode(provider),
                1,
                0,
                0,
                locationManager?.isProviderEnabled(provider) == true,
            )
            return
        }
        lastAcceptedLocation = Location(location)
        if (dutyCycled) {
            requestTimeout?.let { handler?.removeCallbacks(it) }
            requestTimeout = null
            try { locationManager?.removeUpdates(this) } catch (_: SecurityException) {}
            if (startupWarmup) {
                startupWarmup = false
                startupWarmupTimeout?.let { handler?.removeCallbacks(it) }
                startupWarmupTimeout = null
                nextSingleFixAtElapsedMs =
                    SystemClock.elapsedRealtime() + acquisitionIntervalMs()
            }
            scheduleNextSingleFix(provider, requestGeneration)
        }
        if (gpsFix) {
            hasGpsFix = true
        }
        lastFixElapsedMs = SystemClock.elapsedRealtime()
        if (startupWarmup && !allowBeforeRequest) {
            finishStartupWarmup(provider)
        } else if (!dutyCycled) {
            scheduleProviderWatchdog(provider, requestGeneration)
        }
        updateAdaptiveCadence(location)
        nativeOnLocationChanged(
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
            if (gpsFix) 1 else 2,
            location.time / 1000L,
            location.elapsedRealtimeNanos
        )
        if (!gpsFix) {
            nativeOnGnssStatus(2, 2, 0, 0, true)
        }
    }

    @Synchronized
    override fun onProviderEnabled(provider: String) {
        Log.i("ee.felrax.android", "Provider enabled: $provider")
        if (
            enabled &&
            providerCode(provider) == selectedProvider &&
            locationManager != null &&
            handlerThread != null
        ) {
            restartSelectedProvider()
        }
        if (provider == LocationManager.NETWORK_PROVIDER && !usingGps) {
            nativeOnGnssStatus(2, 1, 0, 0, true)
        }
        if (provider == LocationManager.GPS_PROVIDER) {
            nativeOnGnssStatus(1, if (hasGpsFix) 2 else 1, 0, 0, true)
        }
    }

    @Synchronized
    override fun onProviderDisabled(provider: String) {
        Log.i("ee.felrax.android", "Provider disabled: $provider")
        if (providerCode(provider) == activeProviderCode) {
            stopUpdates()
            activeProviderCode = 0
            usingGps = false
        }
        if (provider == LocationManager.GPS_PROVIDER) {
            hasGpsFix = false
            nativeOnGnssStatus(1, 0, 0, 0, false)
        }
        if (provider == LocationManager.NETWORK_PROVIDER && !usingGps) {
            nativeOnGnssStatus(2, 0, 0, 0, false)
        }
    }

    @JvmStatic
    external fun nativeOnLocationChanged(
        latitude: Double,
        longitude: Double,
        accuracy: Double,
        altitude: Double,
        speed: Double,
        bearing: Double,
        provider: Int,
        timestamp: Long,
        elapsedRealtimeNs: Long
    )

    @JvmStatic
    external fun nativeOnHeadingChanged(headingDeg: Double)

    @JvmStatic
    external fun nativeOnGnssStatus(
        provider: Int,
        state: Int,
        usedInFix: Int,
        satelliteCount: Int,
        providerEnabled: Boolean
    )
}

package ee.felrax.runtime

import android.app.Activity
import android.content.Context
import android.content.pm.PackageManager
import android.location.Location
import android.location.LocationListener
import android.location.LocationManager
import android.location.GnssStatus
import android.os.Handler
import android.os.HandlerThread
import android.os.Looper
import android.os.SystemClock
import android.util.Log

object LocationProvider : LocationListener {

    init {
        System.loadLibrary("felrax_android")
    }

    private var locationManager: LocationManager? = null
    private var handlerThread: HandlerThread? = null
    private var handler: Handler? = null
    private var gnssCallback: GnssStatus.Callback? = null
    private var scheduledRequest: Runnable? = null
    private var requestTimeout: Runnable? = null
    private var startupWarmupTimeout: Runnable? = null
    private var providerWatchdog: Runnable? = null
    private var permissionRetry: Runnable? = null
    private var permissionRetryCount = 0
    private var requestGeneration = 0L
    private var dutyCycled = false
    private var activeProviderCode = 0
    private var lastFixElapsedMs = 0L
    private var nextSingleFixAtElapsedMs = 0L
    private var requestStartElapsedNs = 0L

    private var appContext: Context? = null

    @Volatile
    private var usingGps = false
    @Volatile
    private var hasGpsFix = false

    private var enabled = false
    private var intervalMs = 1000L
    @Volatile
    private var selectedProvider = 1

    private const val PERMISSION_CHECK_INTERVAL_MS = 500L
    private const val MAX_PERMISSION_RETRIES = 120
    private const val DUTY_CYCLE_THRESHOLD_MS = 30_000L
    private const val SINGLE_FIX_TIMEOUT_MS = 30_000L
    private const val MAX_LAST_KNOWN_AGE_MS = 30_000L
    private const val STARTUP_WARMUP_MS = 30_000L
    private const val STARTUP_ACQUISITION_INTERVAL_MS = 1_000L
    private const val STARTUP_RETRY_INTERVAL_MS = 5_000L
    private const val CONTINUOUS_WATCHDOG_MIN_MS = 15_000L
    private const val CONTINUOUS_WATCHDOG_MAX_MS = 120_000L
    private val mainHandler = Handler(Looper.getMainLooper())

    @JvmStatic
    @Synchronized
    fun configure(value: Boolean, ms: Long, provider: Int) {
        val nextIntervalMs = ms.coerceAtLeast(100L)
        val changed = enabled != value || intervalMs != nextIntervalMs || selectedProvider != provider
        enabled = value
        intervalMs = nextIntervalMs
        selectedProvider = provider
        if (!changed) {
            if (enabled && locationManager == null) {
                appContext?.let { startLocationInternal(it) }
            }
            return
        }
        Log.i(
            "ee.felrax.android",
            "Location configured enabled=$value interval=${intervalMs}ms provider=$provider"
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
    fun start(activity: Activity) {
        activity.runOnUiThread {
            if (!hasLocationPermission(activity)) {
                activity.requestPermissions(
                    arrayOf(android.Manifest.permission.ACCESS_FINE_LOCATION),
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
        stopUpdates()
        handler?.removeCallbacksAndMessages(null)
        permissionRetry?.let { mainHandler.removeCallbacks(it) }
        permissionRetry = null
        permissionRetryCount = 0
        if (android.os.Build.VERSION.SDK_INT >= android.os.Build.VERSION_CODES.N) {
            gnssCallback?.let { callback ->
                try { locationManager?.unregisterGnssStatusCallback(callback) } catch (_: SecurityException) {}
            }
        }
        gnssCallback = null
        handlerThread?.quitSafely()
        handlerThread = null
        handler = null
        locationManager = null
        activeProviderCode = 0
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

    @Synchronized
    private fun startLocationInternal(ctx: Context) {
        appContext = ctx.applicationContext
        if (!enabled) {
            Log.w("ee.felrax.android", "startLocationInternal skipped (disabled)")
            return
        }

        if (locationManager != null && handlerThread != null) {
            Log.w("ee.felrax.android", "startLocationInternal skipped (already running)")
            return
        }

        Log.i("ee.felrax.android", "Start location internal")
        locationManager = ctx.getSystemService(Context.LOCATION_SERVICE) as LocationManager
        handlerThread = HandlerThread("LocationThread")
        handlerThread!!.start()
        handler = Handler(handlerThread!!.looper)
        if (android.os.Build.VERSION.SDK_INT >= android.os.Build.VERSION_CODES.N) {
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
                        if (hasGpsFix || used > 0) 2 else 1,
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
            }
        }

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
                "Using GPS provider, interval=${intervalMs}ms dutyCycled=$dutyCycled warmup=$startupWarmup"
            )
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
                "Using NETWORK provider, interval=${intervalMs}ms dutyCycled=$dutyCycled warmup=$startupWarmup"
            )
            nativeOnGnssStatus(2, 1, 0, 0, true)
        } catch (e: Exception) {
            Log.e("ee.felrax.android", "Network location provider unavailable", e)
            nativeOnGnssStatus(2, 0, 0, 0, false)
        }
    }

    private fun stopUpdates() {
        requestGeneration++
        dutyCycled = false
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
        nextSingleFixAtElapsedMs = 0L
        requestStartElapsedNs = 0L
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
        startupWarmup = false
        startupWarmupTimeout?.let { handler?.removeCallbacks(it) }
        startupWarmupTimeout = null
        try { locationManager?.removeUpdates(this) } catch (_: SecurityException) {}
        val looper = handlerThread?.looper ?: return
        try {
            locationManager?.requestLocationUpdates(
                provider,
                intervalMs,
                0f,
                this,
                looper
            )
            scheduleProviderWatchdog(provider, requestGeneration)
            Log.d(
                "ee.felrax.android",
                "Startup location warm-up complete provider=$provider interval=${intervalMs}ms"
            )
        } catch (error: Exception) {
            Log.w("ee.felrax.android", "Unable to restore normal location cadence", error)
        }
    }

    private fun usesDutyCycle(): Boolean = intervalMs >= DUTY_CYCLE_THRESHOLD_MS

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

    @Suppress("DEPRECATION")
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
        val retryInterval = if (startupWarmup) {
            STARTUP_RETRY_INTERVAL_MS
        } else {
            intervalMs
        }
        nextSingleFixAtElapsedMs = now + retryInterval
        try {
            locationManager?.requestSingleUpdate(provider, this, handlerThread!!.looper)
            val timeout = Runnable {
                if (generation != requestGeneration) return@Runnable
                try { locationManager?.removeUpdates(this) } catch (_: SecurityException) {}
                scheduleNextSingleFix(provider, generation)
            }
            requestTimeout = timeout
            handler?.postDelayed(
                timeout,
                if (startupWarmup) STARTUP_RETRY_INTERVAL_MS else SINGLE_FIX_TIMEOUT_MS,
            )
        } catch (error: Exception) {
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

    private fun scheduleProviderWatchdog(provider: String, generation: Long) {
        if (dutyCycled || !enabled || generation != requestGeneration) return
        providerWatchdog?.let { handler?.removeCallbacks(it) }
        val watchdogDelay = intervalMs * 2L
            .coerceAtLeast(CONTINUOUS_WATCHDOG_MIN_MS)
            .coerceAtMost(CONTINUOUS_WATCHDOG_MAX_MS)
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
            if (age >= watchdogDelay) {
                Log.w(
                    "ee.felrax.android",
                    "Location callback watchdog expired provider=$provider ageMs=$age; re-registering"
                )
                nativeOnGnssStatus(providerCode(provider), 1, 0, 0, true)
                reRegisterContinuousProvider(provider, generation)
            } else {
                scheduleProviderWatchdog(provider, generation)
            }
        }
        providerWatchdog = watchdog
        handler?.postDelayed(watchdog, watchdogDelay)
    }

    private fun reRegisterContinuousProvider(provider: String, generation: Long) {
        if (generation != requestGeneration || !enabled || dutyCycled) return
        try {
            locationManager?.removeUpdates(this)
            locationManager?.requestLocationUpdates(
                provider,
                if (startupWarmup) STARTUP_ACQUISITION_INTERVAL_MS else intervalMs,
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
        if (dutyCycled) {
            requestTimeout?.let { handler?.removeCallbacks(it) }
            requestTimeout = null
            try { locationManager?.removeUpdates(this) } catch (_: SecurityException) {}
            if (startupWarmup) {
                startupWarmup = false
                startupWarmupTimeout?.let { handler?.removeCallbacks(it) }
                startupWarmupTimeout = null
                nextSingleFixAtElapsedMs = SystemClock.elapsedRealtime() + intervalMs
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
        nativeOnLocationChanged(
            location.latitude,
            location.longitude,
            location.accuracy.toDouble(),
            location.altitude,
            location.speed.toDouble(),
            if (location.hasBearing()) location.bearing.toDouble() else -1.0,
            if (gpsFix) 1 else 2,
            location.time / 1000L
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

    @Suppress("DEPRECATION")
    override fun onStatusChanged(provider: String?, status: Int, extras: android.os.Bundle?) {}

    @JvmStatic
    external fun nativeOnLocationChanged(
        latitude: Double,
        longitude: Double,
        accuracy: Double,
        altitude: Double,
        speed: Double,
        bearing: Double,
        provider: Int,
        timestamp: Long
    )

    @JvmStatic
    external fun nativeOnGnssStatus(
        provider: Int,
        state: Int,
        usedInFix: Int,
        satelliteCount: Int,
        providerEnabled: Boolean
    )
}

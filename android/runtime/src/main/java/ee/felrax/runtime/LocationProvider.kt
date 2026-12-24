package ee.felrax.runtime

import android.app.Activity
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.location.Location
import android.location.LocationManager
import android.location.GnssStatus
import android.os.Handler
import android.os.HandlerThread
import android.os.Looper
import android.os.PowerManager
import android.os.SystemClock
import android.util.Log
import java.lang.ref.WeakReference

object LocationProvider {

    init {
        System.loadLibrary("felrax_android")
    }

    private var locationManager: LocationManager? = null
    private var handlerThread: HandlerThread? = null
    private var handler: Handler? = null
    private var gnssCallback: GnssStatus.Callback? = null
    private var providerStateReceiver: BroadcastReceiver? = null
    private var hostActivity: WeakReference<Activity>? = null
    private var permissionRequestPending = false
    private var permissionDeniedNeedsSync = false
    private var requestPermissionWhenResumed = false
    private var hasReceivedConfiguration = false
    private var requestGeneration = 0L
    private var lastSubscriptionActivityMs: Long? = null
    private var activeProviderCode = 0
    private var activeProviderName: String? = null
    private var automaticProviderSelection = false
    private val fixValidator = LocationFixValidator()
    private val headingSensor = HeadingSensorController { nativeOnHeadingChanged(it) }
    private val cadenceController = LocationCadenceController()
    private val lifecycleObserver = LocationAppLifecycleObserver(
        onForegroundChanged = { setForegroundActive(it) },
        onActivityResumed = { handleActivityResumed(it) },
    )
    private val gnssProbe = GnssRecoveryProbe(
        monitor = LocationProvider,
        context = { currentGnssProbeContext() },
        onProviderDisabled = {
            NativeLocationDispatcher.providerStatus(GNSS_PROVIDER_ID, 4, 0, 0, false)
        },
        onFreshFix = { nativeOnGnssProbeFix() },
    )

    private var appContext: Context? = null

    @Volatile
    private var usingGps = false
    @Volatile
    private var hasGpsFix = false

    private var enabled = false
    private var intervalMs = 1000L
    private var powerMode = LocationCadenceController.POWER_MODE_ADAPTIVE
    @Volatile
    private var selectedProvider = GNSS_PROVIDER_ID

    @Volatile
    private var foregroundActive = false
    private var screenInteractive = true

    private const val LOCATION_PERMISSION_REQUEST_CODE = 1001
    private val mainHandler = Handler(Looper.getMainLooper())
    private val fixProcessor = LocationFixProcessor(
        activeProvider = { activeProviderName },
        providerEnabled = { locationManager?.isProviderEnabled(it) == true },
        acceptFix = fixValidator::accept,
        updateDeclination = headingSensor::setDeclination,
        markGpsFix = { hasGpsFix = true },
        updateCadence = ::updateAdaptiveCadence,
        reportProvider = { provider, state, available ->
            NativeLocationDispatcher.providerStatus(providerCode(provider), state, 0, 0, available)
        },
        reportLocation = { location, gpsFix ->
            NativeLocationDispatcher.locationChanged(
                location.latitude,
                location.longitude,
                location.accuracy.toDouble(),
                if (location.hasAltitude()) location.altitude else Double.NaN,
                if (location.hasSpeed()) location.speed.toDouble() else -1.0,
                if (!headingSensor.isRunning && location.hasBearing()) location.bearing.toDouble() else -1.0,
                if (gpsFix) GNSS_PROVIDER_ID else NETWORK_PROVIDER_ID,
                location.time / 1000L,
                location.elapsedRealtimeNanos,
            )
        },
    )
    private val providerStatusHandler = LocationProviderStatusHandler(
        activeProvider = { activeProviderName },
        shouldRestartActiveProvider = { enabled && locationManager != null && handlerThread != null },
        hasGpsFix = { hasGpsFix },
        restartActiveProvider = ::restartSelectedProvider,
        reportProvider = { provider, state, available ->
            NativeLocationDispatcher.providerStatus(providerCode(provider), state, 0, 0, available)
        },
        startGpsRecovery = ::startGpsRecoveryIfNeeded,
        onGpsDisabled = {
            hasGpsFix = false
            stopGpsRecovery()
        },
    )
    private val locationListener = LocationUpdateListener(
        onLocation = ::handleLocation,
        handleProviderEnabled = ::handleProviderEnabled,
        handleProviderDisabled = ::handleProviderDisabled,
    )

    @JvmStatic
    @Synchronized
    fun configure(value: Boolean, ms: Long, provider: Int, mode: Int, automatic: Boolean) {
        syncPermissionDenied()
        val wasEnabled = enabled
        val requestPermissionForEnable = hasReceivedConfiguration && !wasEnabled && value
        hasReceivedConfiguration = true
        val nextIntervalMs = ms.coerceAtLeast(100L)
        val nextPowerMode = mode.coerceIn(LocationCadenceController.POWER_MODE_ADAPTIVE, LocationCadenceController.POWER_MODE_CONTINUOUS)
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
            NativeLocationDispatcher.providerStatus(selectedProvider, 3, 0, 0, false)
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
        if (!enabled || powerMode != LocationCadenceController.POWER_MODE_ADAPTIVE) return
        stopGpsRecovery()
        reRegisterContinuousProvider(provider, requestGeneration)
    }

    @JvmStatic
    fun start(activity: Activity) {
        activity.runOnUiThread {
            if (!hasLocationPermission(activity)) {
                Log.i("app.felrax", "Location permission unavailable; not starting provider")
                NativeLocationDispatcher.providerStatus(selectedProvider, 3, 0, 0, false)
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

        if (!LocationPermissionPolicy.has(context)) {
            Log.w("app.felrax", "Location permission not granted; provider remains disabled")
            if (locationManager != null || handlerThread != null) stop()
            NativeLocationDispatcher.providerStatus(selectedProvider, 3, 0, 0, false)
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
        NativeLocationDispatcher.providerStatus(if (stoppedProvider == 0) selectedProvider else stoppedProvider, 3, 0, 0, false)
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

    private fun hasLocationPermission(context: Context): Boolean = LocationPermissionPolicy.has(context)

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
            NativeLocationDispatcher.providerStatus(selectedProvider, 3, 0, 0, false)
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
                NativeLocationDispatcher.providerStatus(GNSS_PROVIDER_ID, if (hasGpsFix) 2 else 1, 0, 0, true)
            }

            override fun onStopped() {
                if (!usingGps) return
                hasGpsFix = false
                Log.d("app.felrax", "GNSS listener stopped")
                NativeLocationDispatcher.providerStatus(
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
                NativeLocationDispatcher.providerStatus(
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
            NativeLocationDispatcher.providerStatus(GNSS_PROVIDER_ID, 0, 0, 0, false)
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
            NativeLocationDispatcher.providerStatus(code, 4, 0, 0, available)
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
                NativeLocationDispatcher.providerStatus(providerCode, 0, 0, 0, false)
                return
            }
            if (locationManager?.isProviderEnabled(provider) != true) {
                Log.w("app.felrax", "$provider provider is disabled or unavailable")
                NativeLocationDispatcher.providerStatus(providerCode, 0, 0, 0, false)
                return
            }
            requestProviderUpdates(provider, acquisitionIntervalMs(), handlerThread!!.looper)
            startGpsRecoveryIfNeeded()
            NativeLocationDispatcher.providerStatus(providerCode, 1, 0, 0, true)
            if (fireLastKnown) {
                locationManager
                    ?.getLastKnownLocation(provider)
                    ?.takeIf { LocationFreshness.isRecentLastKnown(it) }
                    ?.let(::handleLocation)
            }
            Log.i(
                "app.felrax",
                "Using $provider provider, reportInterval=${intervalMs}ms acquisitionInterval=${acquisitionIntervalMs()}ms powerMode=$powerMode"
            )
        } catch (error: SecurityException) {
            usingGps = false
            Log.e("app.felrax", "$provider provider permission denied", error)
            NativeLocationDispatcher.providerStatus(providerCode, 0, 0, 0, false)
        } catch (error: Exception) {
            usingGps = false
            Log.e("app.felrax", "$provider provider unavailable", error)
            NativeLocationDispatcher.providerStatus(providerCode, 0, 0, 0, false)
        }
    }

    private fun observeForegroundState(ctx: Context) {
        lifecycleObserver.start(ctx)
    }

    private fun handleActivityResumed(activity: Activity) {
        if (!enabled) return
        if (!hasLocationPermission(activity)) {
            if (locationManager != null || handlerThread != null) stop()
            NativeLocationDispatcher.providerStatus(selectedProvider, 3, 0, 0, false)
        } else if (locationManager == null) {
            Log.i("app.felrax", "Starting location provider after permission became available")
            startLocationInternal(activity.applicationContext)
        }
    }

    private fun releaseForegroundObserver() {
        lifecycleObserver.stop(appContext)
    }

    @Synchronized
    internal fun ensureSubscription(context: Context) {
        if (!enabled || !hasLocationPermission(context)) return
        if (selectedProvider != GNSS_PROVIDER_ID && selectedProvider != NETWORK_PROVIDER_ID) return
        if (locationManager == null || handlerThread?.isAlive != true) {
            stop()
            startFromContext(context)
            return
        }
        val provider = activeProviderName
        if (provider == null) {
            startSelectedProvider(fireLastKnown = false)
            return
        }
        if (locationManager?.isProviderEnabled(provider) != true) return
        val now = SystemClock.elapsedRealtime()
        if (LocationCadenceController.needsSubscriptionRefresh(lastSubscriptionActivityMs, now, acquisitionIntervalMs())) {
            lastSubscriptionActivityMs = now
            reRegisterContinuousProvider(provider, requestGeneration)
        }
    }

    private fun stopUpdates() {
        lastSubscriptionActivityMs = null
        requestGeneration++
        fixValidator.reset()
        stopGpsRecovery()
        resetAdaptiveCadence()
        try { locationManager?.removeUpdates(locationListener) } catch (_: SecurityException) {}
    }

    private fun requestProviderUpdates(provider: String, interval: Long, looper: Looper) {
        val manager = locationManager ?: return
        manager.requestLocationUpdates(provider, interval, 0f, locationListener, looper)
        lastSubscriptionActivityMs = SystemClock.elapsedRealtime()
        if (provider == LocationManager.GPS_PROVIDER) {
            nativeOnGnssAcquisitionInterval(interval)
        }
    }

    private fun acquisitionIntervalMs(): Long =
        cadenceController.acquisitionInterval(powerMode, intervalMs, isUiInteractive())

    private fun resetAdaptiveCadence() {
        cadenceController.reset()
    }

    private fun updateAdaptiveCadence(location: Location) {
        if (cadenceController.update(location, powerMode, isUiInteractive())) {
            location.provider?.let { reRegisterContinuousProvider(it, requestGeneration) }
        }
    }

    @Synchronized
    private fun reRegisterContinuousProvider(
        provider: String,
        generation: Long,
    ) {
        if (generation != requestGeneration || !enabled) return
        if (!hasLocationPermission()) {
            Log.w("app.felrax", "Location watchdog re-register skipped; permission unavailable")
            NativeLocationDispatcher.providerStatus(providerCode(provider), 0, 0, 0, false)
            return
        }
        try {
            locationManager?.removeUpdates(locationListener)
            requestProviderUpdates(provider, acquisitionIntervalMs(), handlerThread!!.looper)
            startGpsRecoveryIfNeeded()
            Log.i("app.felrax", "Location provider re-registered provider=$provider")
        } catch (error: SecurityException) {
            Log.w("app.felrax", "Location permission unavailable while re-registering provider=$provider", error)
            NativeLocationDispatcher.providerStatus(providerCode(provider), 0, 0, 0, false)
        } catch (error: Exception) {
            Log.e("app.felrax", "Location watchdog re-register failed provider=$provider", error)
            handler?.postDelayed({ reRegisterContinuousProvider(provider, generation) }, 60_000L)
        }
    }

    private fun startOrientationSensor() {
        if (!isUiInteractive()) return
        val context = appContext ?: return
        headingSensor.start(context, handler)
    }

    private fun stopOrientationSensor() {
        headingSensor.stop()
    }

    private fun providerCode(provider: String): Int =
        if (provider == LocationManager.GPS_PROVIDER) GNSS_PROVIDER_ID else NETWORK_PROVIDER_ID

    private fun startGpsRecoveryIfNeeded() {
        gnssProbe.startIfNeeded()
    }

    private fun stopGpsRecovery() {
        gnssProbe.stop()
    }

    private fun currentGnssProbeContext(): GnssProbeContext {
        val manager = locationManager
        return GnssProbeContext(
            manager = manager,
            handler = handler,
            looper = handlerThread?.looper,
            shouldProbe = enabled && automaticProviderSelection &&
                activeProviderName == LocationManager.NETWORK_PROVIDER,
            hasPermission = hasLocationPermission(),
            gpsEnabled = runCatching { manager?.isProviderEnabled(LocationManager.GPS_PROVIDER) == true }
                .getOrDefault(false),
            isInteractive = isUiInteractive(),
            powerMode = powerMode,
        )
    }

    @Synchronized
    private fun handleLocation(location: Location) {
        if (location.provider == activeProviderName) lastSubscriptionActivityMs = SystemClock.elapsedRealtime()
        fixProcessor.handle(location)
    }

    @Synchronized
    private fun handleProviderEnabled(provider: String) {
        providerStatusHandler.onProviderEnabled(provider)
    }

    @Synchronized
    private fun handleProviderDisabled(provider: String) {
        providerStatusHandler.onProviderDisabled(provider)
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

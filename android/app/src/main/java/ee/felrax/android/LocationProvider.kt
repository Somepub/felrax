package ee.felrax.android

import android.app.Activity
import android.content.Context
import android.content.pm.PackageManager
import android.location.Location
import android.location.LocationListener
import android.location.LocationManager
import android.os.Handler
import android.os.HandlerThread
import android.os.Looper
import android.util.Log

object LocationProvider : LocationListener {

    init {
        System.loadLibrary("felrax_android")
    }

    private var locationManager: LocationManager? = null
    private var handlerThread: HandlerThread? = null
    private var handler: Handler? = null

    private var appContext: Context? = null

    private var usingGps = false
    private var lastGpsFixTime = 0L
    private var gpsStartedTime = 0L
    private var nextGpsRetryTime = 0L

    private var enabled = false
    private var intervalMs = 1000L
    private var mode = 0

    private const val GPS_TIMEOUT_GRACE_MS = 15_000L
    private const val GPS_RETRY_MS = 30_000L
    private const val CHECK_INTERVAL_MS = 5_000L
    private const val PERMISSION_CHECK_INTERVAL_MS = 500L

    @JvmStatic
    fun setEnabled(value: Boolean) {
        enabled = value
        Log.i("ee.felrax.android", "setEnabled=$value")
        if (!enabled) {
            stop()
        } else if (locationManager == null) {
            appContext?.let { startLocationInternal(it) }
        }
    }

    @JvmStatic
    fun setIntervalMs(ms: Long) {
        intervalMs = ms
        Log.i("ee.felrax.android", "setIntervalMs=$ms")
        if (locationManager != null && handlerThread != null) {
            when {
                mode == 1 -> startGps(fireLastKnown = false)
                mode == 2 -> startNetwork()
                else -> if (usingGps) startGps(fireLastKnown = false) else startNetwork()
            }
        } else if (enabled && locationManager == null) {
            appContext?.let { startLocationInternal(it) }
        }
    }

    @JvmStatic
    fun setMode(m: Int) {
        mode = m
        Log.i("ee.felrax.android", "setMode=$m")
        if (locationManager != null && handlerThread != null) {
            when (mode) {
                1 -> startGps(fireLastKnown = false)
                2 -> startNetwork()
            }
        } else if (enabled && locationManager == null) {
            appContext?.let { startLocationInternal(it) }
        }
    }

    @JvmStatic
    fun start(activity: Activity) {
        activity.runOnUiThread {
            if (
                activity.checkSelfPermission(
                    android.Manifest.permission.ACCESS_FINE_LOCATION
                ) != PackageManager.PERMISSION_GRANTED
            ) {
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

        enabled = true
        startLocationInternal(ctx)
    }

    @JvmStatic
    fun stop() {
        handler?.removeCallbacksAndMessages(null)
        locationManager?.removeUpdates(this)
        handlerThread?.quitSafely()
        handlerThread = null
        handler = null
        locationManager = null
    }

    private fun waitForPermission(activity: Activity) {
        Handler(Looper.getMainLooper()).postDelayed({
            if (
                activity.checkSelfPermission(
                    android.Manifest.permission.ACCESS_FINE_LOCATION
                ) == PackageManager.PERMISSION_GRANTED
            ) {
                Log.i("ee.felrax.android", "Permission granted")
                startLocationInternal(activity)
            } else {
                waitForPermission(activity)
            }
        }, PERMISSION_CHECK_INTERVAL_MS)
    }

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

        when (mode) {
            1 -> startGps(fireLastKnown = true)
            2 -> startNetwork()
            else -> {
                startNetwork()
                if (locationManager!!.isProviderEnabled(LocationManager.GPS_PROVIDER)) {
                    handler?.postDelayed({ startGps(fireLastKnown = true) }, 2_000L)
                }
            }
        }

        if (mode == 0) {
            scheduleGpsTimeoutCheck()
        }
    }

    private fun startGps(fireLastKnown: Boolean = false) {
        stopUpdates()
        usingGps = true
        lastGpsFixTime = 0L
        gpsStartedTime = System.currentTimeMillis()
        nextGpsRetryTime = 0L
        try {
            locationManager?.requestLocationUpdates(
                LocationManager.GPS_PROVIDER,
                intervalMs,
                0f,
                this,
                handlerThread!!.looper
            )
            if (fireLastKnown) {
                locationManager
                    ?.getLastKnownLocation(LocationManager.GPS_PROVIDER)
                    ?.let { onLocationChanged(it) }
            }
            Log.i("ee.felrax.android", "Using GPS provider, interval=${intervalMs}ms")
        } catch (e: SecurityException) {
            Log.e("ee.felrax.android", "GPS permission missing", e)
            startNetwork()
        }
    }

    private fun startNetwork() {
        stopUpdates()
        usingGps = false
        if (mode == 0) {
            nextGpsRetryTime = System.currentTimeMillis() + GPS_RETRY_MS
        }
        try {
            locationManager?.requestLocationUpdates(
                LocationManager.NETWORK_PROVIDER,
                intervalMs,
                0f,
                this,
                handlerThread!!.looper
            )
            Log.i("ee.felrax.android", "Using NETWORK provider, interval=${intervalMs}ms")
        } catch (e: SecurityException) {
            Log.e("ee.felrax.android", "Network location permission missing", e)
        }
    }

    private fun stopUpdates() {
        try { locationManager?.removeUpdates(this) } catch (_: SecurityException) {}
    }

    private fun scheduleGpsTimeoutCheck() {
        handler?.postDelayed(object : Runnable {
            override fun run() {
                checkGpsTimeout()
                handler?.postDelayed(this, CHECK_INTERVAL_MS)
            }
        }, CHECK_INTERVAL_MS)
    }

    private fun checkGpsTimeout() {
        if (mode != 0) return

        val now = System.currentTimeMillis()

        if (usingGps) {
            val lastActivity = if (lastGpsFixTime > 0) lastGpsFixTime else gpsStartedTime
            val timeoutMs = intervalMs + GPS_TIMEOUT_GRACE_MS
            if (lastActivity > 0 && now - lastActivity > timeoutMs) {
                Log.i("ee.felrax.android", "GPS stale → switching to NETWORK")
                startNetwork()
            }
        } else if (
            now >= nextGpsRetryTime &&
            locationManager?.isProviderEnabled(LocationManager.GPS_PROVIDER) == true
        ) {
            Log.i("ee.felrax.android", "Retrying GPS provider")
            startGps(fireLastKnown = false)
        }
    }

    override fun onLocationChanged(location: Location) {
        if (location.provider == LocationManager.GPS_PROVIDER) {
            lastGpsFixTime = System.currentTimeMillis()
            if (!usingGps && mode == 0) startGps()
        }

        nativeOnLocationChanged(
            location.latitude,
            location.longitude,
            location.accuracy.toDouble(),
            location.altitude,
            location.speed.toDouble(),
            if (location.hasBearing()) location.bearing.toDouble() else -1.0
        )
    }

    override fun onProviderEnabled(provider: String) {
        Log.i("ee.felrax.android", "Provider enabled: $provider")
        if (provider == LocationManager.GPS_PROVIDER && mode == 0) startGps()
    }

    override fun onProviderDisabled(provider: String) {
        Log.i("ee.felrax.android", "Provider disabled: $provider")
        if (provider == LocationManager.GPS_PROVIDER && mode == 0) startNetwork()
    }

    override fun onStatusChanged(provider: String?, status: Int, extras: android.os.Bundle?) {}

    @JvmStatic
    external fun nativeOnLocationChanged(
        latitude: Double,
        longitude: Double,
        accuracy: Double,
        altitude: Double,
        speed: Double,
        bearing: Double
    )
}

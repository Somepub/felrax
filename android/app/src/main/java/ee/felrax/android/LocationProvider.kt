package ee.felrax.android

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
import android.util.Log

object LocationProvider : LocationListener {

    init {
        System.loadLibrary("felrax_android")
    }

    private var locationManager: LocationManager? = null
    private var handlerThread: HandlerThread? = null
    private var handler: Handler? = null
    private var gnssCallback: GnssStatus.Callback? = null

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
            startSelectedProvider(fireLastKnown = false)
        }
    }

    @JvmStatic
    @Synchronized
    fun selectProvider(provider: Int) {
        if (selectedProvider == provider) return
        selectedProvider = provider
        if (!enabled || locationManager == null || handlerThread == null) return
        startSelectedProvider(fireLastKnown = false)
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
        usingGps = false
        hasGpsFix = false
        handler?.removeCallbacksAndMessages(null)
        locationManager?.removeUpdates(this)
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
        nativeOnGnssStatus(selectedProvider, 3, 0, 0, false)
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
            }
        }
    }

    private fun startGps(fireLastKnown: Boolean = false) {
        usingGps = false
        hasGpsFix = false
        stopUpdates()
        usingGps = true
        try {
            if (locationManager?.isProviderEnabled(LocationManager.GPS_PROVIDER) != true) {
                Log.w("ee.felrax.android", "GPS provider is disabled")
                nativeOnGnssStatus(1, 0, 0, 0, false)
                return
            }
            locationManager?.requestLocationUpdates(
                LocationManager.GPS_PROVIDER,
                intervalMs,
                0f,
                this,
                handlerThread!!.looper
            )
            nativeOnGnssStatus(1, 1, 0, 0, true)
            if (fireLastKnown) {
                locationManager
                    ?.getLastKnownLocation(LocationManager.GPS_PROVIDER)
                    ?.let { onLocationChanged(it) }
            }
            Log.i("ee.felrax.android", "Using GPS provider, interval=${intervalMs}ms")
        } catch (e: Exception) {
            Log.e("ee.felrax.android", "GPS provider unavailable", e)
            nativeOnGnssStatus(1, 0, 0, 0, false)
        }
    }

    private fun startNetwork(fireLastKnown: Boolean = false) {
        usingGps = false
        hasGpsFix = false
        stopUpdates()
        try {
            if (locationManager?.isProviderEnabled(LocationManager.NETWORK_PROVIDER) != true) {
                Log.w("ee.felrax.android", "Network location provider is disabled")
                nativeOnGnssStatus(2, 0, 0, 0, false)
                return
            }
            locationManager?.requestLocationUpdates(
                LocationManager.NETWORK_PROVIDER,
                intervalMs,
                0f,
                this,
                handlerThread!!.looper
            )
            if (fireLastKnown) {
                locationManager
                    ?.getLastKnownLocation(LocationManager.NETWORK_PROVIDER)
                    ?.let { onLocationChanged(it) }
            }
            Log.i("ee.felrax.android", "Using NETWORK provider, interval=${intervalMs}ms")
            nativeOnGnssStatus(2, 1, 0, 0, true)
        } catch (e: Exception) {
            Log.e("ee.felrax.android", "Network location provider unavailable", e)
            nativeOnGnssStatus(2, 0, 0, 0, false)
        }
    }

    private fun stopUpdates() {
        try { locationManager?.removeUpdates(this) } catch (_: SecurityException) {}
    }

    override fun onLocationChanged(location: Location) {
        val gpsFix = location.provider == LocationManager.GPS_PROVIDER
        val expectedGps = selectedProvider == 1
        if (gpsFix != expectedGps) {
            Log.d(
                "ee.felrax.android",
                "Ignoring stale ${location.provider} location; selectedProvider=$selectedProvider"
            )
            return
        }
        if (gpsFix) {
            hasGpsFix = true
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

    override fun onProviderEnabled(provider: String) {
        Log.i("ee.felrax.android", "Provider enabled: $provider")
        if (provider == LocationManager.NETWORK_PROVIDER && !usingGps) {
            nativeOnGnssStatus(2, 1, 0, 0, true)
        }
        if (provider == LocationManager.GPS_PROVIDER) {
            nativeOnGnssStatus(1, if (hasGpsFix) 2 else 1, 0, 0, true)
        }
    }

    override fun onProviderDisabled(provider: String) {
        Log.i("ee.felrax.android", "Provider disabled: $provider")
        if (provider == LocationManager.GPS_PROVIDER) {
            hasGpsFix = false
            nativeOnGnssStatus(1, 0, 0, 0, false)
        }
        if (provider == LocationManager.NETWORK_PROVIDER && !usingGps) {
            nativeOnGnssStatus(2, 0, 0, 0, false)
        }
    }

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

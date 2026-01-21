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

    private var usingGps = false
    private var lastGpsFixTime = 0L

    private const val GPS_TIMEOUT_MS = 15_000L
    private const val CHECK_INTERVAL_MS = 5_000L
    private const val PERMISSION_CHECK_INTERVAL_MS = 500L

    // Todo:: polling settings in UI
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

                Log.i("ee.felrax.android ", "Requested location permission")
                waitForPermission(activity)
                return@runOnUiThread
            }

            startLocationInternal(activity)
        }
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
                Log.i("ee.felrax.android ", "Permission granted")
                startLocationInternal(activity)
            } else {
                waitForPermission(activity)
            }
        }, PERMISSION_CHECK_INTERVAL_MS)
    }

    private fun startLocationInternal(activity: Activity) {
        Log.i("ee.felrax.android ", "Start location interval")

        locationManager =
            activity.getSystemService(Context.LOCATION_SERVICE) as LocationManager

        handlerThread = HandlerThread("LocationThread")
        handlerThread!!.start()
        handler = Handler(handlerThread!!.looper)

        startNetwork()

        if (locationManager!!.isProviderEnabled(LocationManager.GPS_PROVIDER)) {
            handler?.postDelayed({
                startGps()
            }, 2_000L)
        }

        scheduleGpsTimeoutCheck()
    }

    private fun startGps() {
        stopUpdates()
        usingGps = true
        lastGpsFixTime = 0L

        try {
            locationManager?.requestLocationUpdates(
                LocationManager.GPS_PROVIDER,
                1000L,
                0f,
                this,
                handlerThread!!.looper
            )
            locationManager
                ?.getLastKnownLocation(LocationManager.GPS_PROVIDER)
                ?.let { location ->
                    Log.d("GPS", "Using last known GPS location")
                    onLocationChanged(location)
                }
            Log.i("ee.felrax.android ", "Using GPS provider")
        } catch (e: SecurityException) {
            Log.e("ee.felrax.android ", "GPS permission missing", e)
            startNetwork()
        }
    }

    private fun startNetwork() {
        stopUpdates()
        usingGps = false

        try {
            locationManager?.requestLocationUpdates(
                LocationManager.NETWORK_PROVIDER,
                2000L,
                0f,
                this,
                handlerThread!!.looper
            )
            Log.i("ee.felrax.android ", "Using NETWORK provider")
        } catch (e: SecurityException) {
            Log.e("ee.felrax.android ", "Network location permission missing", e)
        }
    }

    private fun stopUpdates() {
        try {
            locationManager?.removeUpdates(this)
        } catch (_: SecurityException) {
        }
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
        if (usingGps && lastGpsFixTime > 0) {
            val now = System.currentTimeMillis()
            if (now - lastGpsFixTime > GPS_TIMEOUT_MS) {
                Log.i("ee.felrax.android ", "GPS stale → switching to NETWORK")
                startNetwork()
            }
        }
    }

    override fun onLocationChanged(location: Location) {
        if (location.provider == LocationManager.GPS_PROVIDER) {
            lastGpsFixTime = System.currentTimeMillis()

            if (!usingGps) {
                startGps()
            }
        }

        Log.i(
            "ee.felrax.android ",
            "Location ${location.latitude}, ${location.longitude} acc=${location.accuracy}"
        )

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
        Log.i("ee.felrax.android ", "Provider enabled: $provider")
        if (provider == LocationManager.GPS_PROVIDER) {
            startGps()
        }
    }

    override fun onProviderDisabled(provider: String) {
        Log.i("ee.felrax.android ", "Provider disabled: $provider")
        if (provider == LocationManager.GPS_PROVIDER) {
            startNetwork()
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
        bearing: Double
    )
}

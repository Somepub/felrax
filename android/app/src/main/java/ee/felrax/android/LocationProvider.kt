package ee.felrax.android

import android.app.Activity
import android.content.Context
import android.location.Location
import android.location.LocationListener
import android.location.LocationManager
import android.os.Bundle
import android.util.Log

object LocationProvider : LocationListener {
    private var locationManager: LocationManager? = null

    @JvmStatic
    fun start(activity: Activity) {
        activity.runOnUiThread {
            if (activity.checkSelfPermission(android.Manifest.permission.ACCESS_FINE_LOCATION)
                != android.content.pm.PackageManager.PERMISSION_GRANTED
            ) {
                activity.requestPermissions(
                    arrayOf(android.Manifest.permission.ACCESS_FINE_LOCATION),
                    1001
                )
                return@runOnUiThread
            }

            locationManager =
                activity.getSystemService(Context.LOCATION_SERVICE) as LocationManager

            locationManager?.requestLocationUpdates(
                LocationManager.GPS_PROVIDER,
                1000L,
                0f,
                this
            )
        }
    }


    @JvmStatic
    fun stop(activity: Activity) {
        activity.runOnUiThread {
            locationManager?.removeUpdates(this)
            locationManager = null
        }
    }

    override fun onLocationChanged(location: Location) {
        Log.e("ee.felrax.android", "Location: ${location.latitude}, ${location.longitude}")
        nativeOnLocationChanged(
                location.latitude,
                location.longitude,
                location.accuracy,
                location.altitude,
                location.speed,
        )
    }

    @JvmStatic
    external fun nativeOnLocationChanged(
            latitude: Double,
            longitude: Double,
            accuracy: Float,
            altitude: Double,
            speed: Float,
    )
    override fun onStatusChanged(provider: String?, status: Int, extras: Bundle?) {}
    override fun onProviderEnabled(provider: String) {}
    override fun onProviderDisabled(provider: String) {}

    @JvmStatic
    fun onRequestPermissionsResult(
        activity: Activity,
        requestCode: Int,
        grantResults: IntArray
    ) {
        if (requestCode == 1001 &&
            grantResults.isNotEmpty() &&
            grantResults[0] == android.content.pm.PackageManager.PERMISSION_GRANTED
        ) {
            start(activity)
        }
    }

}

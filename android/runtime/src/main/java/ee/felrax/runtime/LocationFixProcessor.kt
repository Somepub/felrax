package ee.felrax.runtime

import android.hardware.GeomagneticField
import android.location.Location
import android.location.LocationManager
import android.util.Log

internal class LocationFixProcessor(
    private val activeProvider: () -> String?,
    private val providerEnabled: (String) -> Boolean,
    private val acceptFix: (Location) -> Boolean,
    private val updateDeclination: (Double) -> Unit,
    private val markGpsFix: () -> Unit,
    private val updateCadence: (Location) -> Unit,
    private val reportProvider: (String, Int, Boolean) -> Unit,
    private val reportLocation: (Location, Boolean) -> Unit,
) {
    fun handle(location: Location) {
        val provider = location.provider ?: return
        val gpsFix = provider == LocationManager.GPS_PROVIDER
        if (provider != activeProvider()) {
            Log.d("app.felrax", "Ignoring stale $provider location; activeProvider=${activeProvider()}")
            return
        }
        if (!acceptFix(location)) {
            Log.w("app.felrax", "Ignoring poor or implausible $provider location accuracy=${location.accuracy}")
            reportProvider(provider, 1, providerEnabled(provider))
            return
        }
        updateDeclination(
            GeomagneticField(
                location.latitude.toFloat(),
                location.longitude.toFloat(),
                if (location.hasAltitude()) location.altitude.toFloat() else 0f,
                System.currentTimeMillis(),
            ).declination.toDouble(),
        )
        if (gpsFix) markGpsFix()
        updateCadence(location)
        reportLocation(location, gpsFix)
        if (!gpsFix) reportProvider(LocationManager.NETWORK_PROVIDER, 2, true)
    }
}

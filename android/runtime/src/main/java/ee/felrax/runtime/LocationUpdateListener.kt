package ee.felrax.runtime

import android.location.Location
import androidx.core.location.LocationListenerCompat

internal class LocationUpdateListener(
    private val onLocation: (Location) -> Unit,
    private val handleProviderEnabled: (String) -> Unit,
    private val handleProviderDisabled: (String) -> Unit,
) : LocationListenerCompat {
    override fun onLocationChanged(location: Location) = onLocation(location)

    override fun onProviderEnabled(provider: String) = handleProviderEnabled(provider)

    override fun onProviderDisabled(provider: String) = handleProviderDisabled(provider)
}

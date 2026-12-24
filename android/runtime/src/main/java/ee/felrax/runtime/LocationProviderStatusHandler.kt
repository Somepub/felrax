package ee.felrax.runtime

import android.location.LocationManager
import android.util.Log

internal class LocationProviderStatusHandler(
    private val activeProvider: () -> String?,
    private val shouldRestartActiveProvider: () -> Boolean,
    private val hasGpsFix: () -> Boolean,
    private val restartActiveProvider: () -> Unit,
    private val reportProvider: (String, Int, Boolean) -> Unit,
    private val startGpsRecovery: () -> Unit,
    private val onGpsDisabled: () -> Unit,
) {
    fun onProviderEnabled(provider: String) {
        Log.i("app.felrax", "Provider enabled: $provider")
        if (shouldRestartActiveProvider() && provider == activeProvider()) {
            restartActiveProvider()
        }
        if (provider == activeProvider()) {
            val state = if (provider == LocationManager.GPS_PROVIDER && hasGpsFix()) 2 else 1
            reportProvider(provider, state, true)
        } else {
            reportProvider(provider, 4, true)
            if (provider == LocationManager.GPS_PROVIDER && activeProvider() == LocationManager.NETWORK_PROVIDER) {
                startGpsRecovery()
            }
        }
    }

    fun onProviderDisabled(provider: String) {
        Log.i("app.felrax", "Provider disabled: $provider")
        if (provider == activeProvider()) {
            Log.w("app.felrax", "Active location provider disabled provider=$provider")
            reportProvider(provider, 0, false)
        } else {
            reportProvider(provider, 4, false)
        }
        if (provider == LocationManager.GPS_PROVIDER) onGpsDisabled()
    }
}

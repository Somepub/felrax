package ee.felrax.runtime

import android.location.Location
import android.location.LocationManager
import android.os.SystemClock

internal class LocationFixValidator {
    private var lastAccepted: Location? = null

    fun reset() {
        lastAccepted = null
    }

    fun accept(location: Location): Boolean {
        if (!location.latitude.isFinite() || !location.longitude.isFinite()) return false
        if (!location.accuracy.isFinite() || location.accuracy < 0f) return false
        if (location.elapsedRealtimeNanos > 0L) {
            val ageNs = SystemClock.elapsedRealtimeNanos() - location.elapsedRealtimeNanos
            if (ageNs < 0L || ageNs > MAX_LOCATION_AGE_NS) return false
        } else if (location.time > 0L) {
            val ageMs = kotlin.math.abs(System.currentTimeMillis() - location.time)
            if (ageMs > MAX_LOCATION_AGE_MS) return false
        }
        val maximumAccuracy =
            if (location.provider == LocationManager.GPS_PROVIDER) MAX_GPS_ACCURACY_METERS
            else MAX_NETWORK_ACCURACY_METERS
        if (location.accuracy > maximumAccuracy) return false

        val previous = lastAccepted
        if (
            previous != null &&
            location.elapsedRealtimeNanos > 0L &&
            previous.elapsedRealtimeNanos > 0L &&
            location.elapsedRealtimeNanos >= previous.elapsedRealtimeNanos
        ) {
            val elapsedSeconds =
                (location.elapsedRealtimeNanos - previous.elapsedRealtimeNanos) / 1_000_000_000.0
            if (elapsedSeconds < MAX_JUMP_INTERVAL_SECONDS) {
                val distance = previous.distanceTo(location).toDouble()
                val uncertainty = maxOf(previous.accuracy, location.accuracy, 5f).toDouble() * 3.0
                val movementBudget = BASE_MOVEMENT_BUDGET_METERS + elapsedSeconds * MAX_SPEED_METERS_PER_SECOND + uncertainty
                if (distance > movementBudget) return false
            }
        }
        lastAccepted = Location(location)
        return true
    }

    private companion object {
        const val MAX_LOCATION_AGE_NS = 120_000_000_000L
        const val MAX_LOCATION_AGE_MS = 120_000L
        const val MAX_GPS_ACCURACY_METERS = 1_000f
        const val MAX_NETWORK_ACCURACY_METERS = 5_000f
        const val MAX_JUMP_INTERVAL_SECONDS = 120.0
        const val BASE_MOVEMENT_BUDGET_METERS = 250.0
        const val MAX_SPEED_METERS_PER_SECOND = 100.0
    }
}

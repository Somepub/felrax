package ee.felrax.runtime

import android.location.Location
import android.os.SystemClock
import android.util.Log

internal object LocationFreshness {
    fun isRecentLastKnown(location: Location): Boolean {
        val elapsedNs = location.elapsedRealtimeNanos
        if (elapsedNs <= 0L) {
            Log.d(TAG, "Ignoring last-known $location without elapsed realtime")
            return false
        }
        val ageMs = ((SystemClock.elapsedRealtimeNanos() - elapsedNs) / 1_000_000L)
            .coerceAtLeast(0L)
        if (ageMs > MAX_LAST_KNOWN_AGE_MS) {
            Log.d(
                TAG,
                "Ignoring stale last-known location age=${ageMs}ms max=${MAX_LAST_KNOWN_AGE_MS}ms provider=${location.provider}",
            )
            return false
        }
        Log.d(TAG, "Using fresh last-known location age=${ageMs}ms provider=${location.provider}")
        return true
    }

    private const val TAG = "app.felrax"
    private const val MAX_LAST_KNOWN_AGE_MS = 30_000L
}

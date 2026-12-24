package ee.felrax.runtime

import android.location.Location
import android.os.SystemClock

internal class LocationCadenceController {
    private var intervalMs = FAST_INTERVAL_MS
    private var referenceLocation: Location? = null
    private var stationarySinceMs = 0L

    fun acquisitionInterval(powerMode: Int, reportIntervalMs: Long, isInteractive: Boolean): Long =
        when {
            powerMode == POWER_MODE_CONTINUOUS -> FAST_INTERVAL_MS
            powerMode == POWER_MODE_BATTERY_SAVER ->
                reportIntervalMs.coerceAtLeast(BATTERY_SAVER_MIN_INTERVAL_MS)
            !isInteractive -> reportIntervalMs.coerceIn(
                BACKGROUND_MIN_INTERVAL_MS,
                BACKGROUND_MAX_INTERVAL_MS,
            )
            else -> intervalMs
        }

    fun reset() {
        intervalMs = FAST_INTERVAL_MS
        referenceLocation = null
        stationarySinceMs = 0L
    }

    fun update(location: Location, powerMode: Int, isInteractive: Boolean): Boolean {
        if (powerMode != POWER_MODE_ADAPTIVE || !isInteractive) return false
        val now = SystemClock.elapsedRealtime()
        val previous = referenceLocation
        if (previous == null) {
            referenceLocation = location
            stationarySinceMs = now
            return false
        }
        val moved = previous.distanceTo(location) >= MOVEMENT_METERS ||
            (location.hasSpeed() && location.speed >= 1.0f)
        if (moved) {
            referenceLocation = location
            stationarySinceMs = now
            return changeInterval(FAST_INTERVAL_MS)
        }
        if (stationarySinceMs == 0L) stationarySinceMs = now
        val stationaryFor = now - stationarySinceMs
        val target = when {
            stationaryFor >= STATIONARY_AFTER_MS -> STATIONARY_INTERVAL_MS
            stationaryFor >= SETTLED_AFTER_MS -> SETTLED_INTERVAL_MS
            else -> FAST_INTERVAL_MS
        }
        return changeInterval(target)
    }

    private fun changeInterval(target: Long): Boolean {
        if (target == intervalMs) return false
        intervalMs = target
        return true
    }

    internal companion object {
        // Android offers no listener query. Allow at least three acquisition periods
        // before treating an otherwise healthy subscription as silent.
        fun needsSubscriptionRefresh(lastActivityMs: Long?, nowMs: Long, intervalMs: Long): Boolean =
            lastActivityMs == null || nowMs - lastActivityMs >= maxOf(180_000L, intervalMs * 3)

        const val POWER_MODE_ADAPTIVE = 0
        const val POWER_MODE_BATTERY_SAVER = 1
        const val POWER_MODE_CONTINUOUS = 2
        const val FAST_INTERVAL_MS = 1_000L

        private const val BATTERY_SAVER_MIN_INTERVAL_MS = 30_000L
        private const val BACKGROUND_MIN_INTERVAL_MS = 30_000L
        private const val BACKGROUND_MAX_INTERVAL_MS = 60_000L
        private const val SETTLED_INTERVAL_MS = 5_000L
        private const val STATIONARY_INTERVAL_MS = 15_000L
        private const val SETTLED_AFTER_MS = 15_000L
        private const val STATIONARY_AFTER_MS = 60_000L
        private const val MOVEMENT_METERS = 2.5f
    }
}

package ee.felrax.runtime

import android.location.Location
import android.location.LocationManager
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.util.Log
import androidx.core.location.LocationListenerCompat
import androidx.core.location.LocationManagerCompat
import androidx.core.location.LocationRequestCompat

internal data class GnssProbeContext(
    val manager: LocationManager?,
    val handler: Handler?,
    val looper: Looper?,
    val shouldProbe: Boolean,
    val hasPermission: Boolean,
    val gpsEnabled: Boolean,
    val isInteractive: Boolean,
    val powerMode: Int,
)

internal class GnssRecoveryProbe(
    private val monitor: Any,
    private val context: () -> GnssProbeContext,
    private val onProviderDisabled: () -> Unit,
    private val onFreshFix: () -> Unit,
) {
    private var listener: LocationListenerCompat? = null
    private var task: Runnable? = null
    private var backoffMs = 0L
    private var lastFix: Location? = null

    fun startIfNeeded(): Unit = synchronized(monitor) {
        val state = context()
        if (!state.shouldProbe || listener != null || task != null) return@synchronized
        val manager = state.manager ?: return@synchronized
        val looper = state.looper ?: return@synchronized
        if (!state.hasPermission || !state.gpsEnabled) return@synchronized

        val probeListener = object : LocationListenerCompat {
            override fun onLocationChanged(location: Location) {
                synchronized(monitor) {
                    if (listener === this) handleFix(location)
                }
            }

            override fun onProviderDisabled(provider: String) {
                synchronized(monitor) {
                    if (listener !== this) return
                    stop()
                    onProviderDisabled()
                }
            }
        }
        try {
            val request = LocationRequestCompat.Builder(PROBE_INTERVAL_MS)
                .setQuality(LocationRequestCompat.QUALITY_HIGH_ACCURACY)
                .setDurationMillis(PROBE_WINDOW_MS)
                .build()
            LocationManagerCompat.requestLocationUpdates(
                manager,
                LocationManager.GPS_PROVIDER,
                request,
                probeListener,
                looper,
            )
            listener = probeListener
            schedule(PROBE_WINDOW_MS) {
                removeListener()
                schedule(nextRetryDelay()) { startIfNeeded() }
            }
        } catch (error: Exception) {
            Log.w(TAG, "Unable to start GNSS recovery probe", error)
            schedule(nextRetryDelay()) { startIfNeeded() }
        }
    }

    fun stop() = synchronized(monitor) {
        task?.let { context().handler?.removeCallbacks(it) }
        task = null
        removeListener()
        backoffMs = 0L
        lastFix = null
    }

    private fun schedule(delayMs: Long, action: () -> Unit) {
        val handler = context().handler ?: return
        val scheduled = object : Runnable {
            override fun run() {
                synchronized(monitor) {
                    if (task !== this) return
                    task = null
                    action()
                }
            }
        }
        task = scheduled
        handler.postDelayed(scheduled, delayMs)
    }

    private fun nextRetryDelay(): Long {
        val state = context()
        if (state.powerMode == POWER_MODE_CONTINUOUS ||
            (state.isInteractive && state.powerMode == POWER_MODE_ADAPTIVE)
        ) return INTERACTIVE_RETRY_MS
        backoffMs = if (backoffMs == 0L) BACKGROUND_RETRY_MS
            else (backoffMs * 2).coerceAtMost(MAX_RETRY_MS)
        return backoffMs
    }

    private fun removeListener() {
        val current = listener ?: return
        listener = null
        runCatching { context().manager?.removeUpdates(current) }
            .onFailure { Log.w(TAG, "Unable to remove GNSS recovery probe", it) }
    }

    private fun handleFix(location: Location) {
        if (!isFreshFix(location)) return
        val previous = lastFix
        val newer = when {
            previous == null -> true
            location.elapsedRealtimeNanos > 0L && previous.elapsedRealtimeNanos > 0L ->
                location.elapsedRealtimeNanos > previous.elapsedRealtimeNanos
            else -> location.time > previous.time
        }
        if (newer) {
            lastFix = Location(location)
            onFreshFix()
        }
    }

    private fun isFreshFix(location: Location): Boolean {
        if (
            !location.latitude.isFinite() ||
            !location.longitude.isFinite() ||
            !location.accuracy.isFinite() ||
            location.accuracy < 0f ||
            location.accuracy > MAX_ACCURACY_METERS
        ) return false
        if (location.elapsedRealtimeNanos > 0L) {
            val ageNs = SystemClock.elapsedRealtimeNanos() - location.elapsedRealtimeNanos
            return ageNs in 0L..(MAX_FIX_AGE_MS * 1_000_000L)
        }
        if (location.time <= 0L) return false
        return kotlin.math.abs(System.currentTimeMillis() - location.time) <= MAX_FIX_AGE_MS
    }

    private companion object {
        const val TAG = "app.felrax"
        const val POWER_MODE_ADAPTIVE = 0
        const val POWER_MODE_CONTINUOUS = 2
        const val PROBE_INTERVAL_MS = 5_000L
        const val PROBE_WINDOW_MS = 20_000L
        const val INTERACTIVE_RETRY_MS = 10_000L
        const val BACKGROUND_RETRY_MS = 60_000L
        const val MAX_RETRY_MS = 300_000L
        const val MAX_FIX_AGE_MS = PROBE_INTERVAL_MS
        const val MAX_ACCURACY_METERS = 1_000f
    }
}

package ee.felrax.runtime

import android.content.Context
import android.hardware.Sensor
import android.hardware.SensorEvent
import android.hardware.SensorEventListener
import android.hardware.SensorManager
import android.hardware.display.DisplayManager
import android.os.Handler
import android.os.SystemClock
import android.util.Log
import android.view.Display
import android.view.Surface

internal class HeadingSensorController(
    private val onHeadingChanged: (Double) -> Unit,
) {
    private var sensorManager: SensorManager? = null
    private var sensorListener: SensorEventListener? = null
    private var displayManager: DisplayManager? = null
    private var displayListener: DisplayManager.DisplayListener? = null
    private var displayRotation = Surface.ROTATION_0
    private var reliable = true
    private var declinationDeg = 0.0
    private var lastHeadingDeg = Double.NaN
    private var lastHeadingSentDeg = Double.NaN
    private var lastEmitElapsedMs = 0L
    private var lastUpdateElapsedMs = 0L

    val isRunning: Boolean
        @Synchronized get() = sensorListener != null

    @Synchronized
    fun setDeclination(degrees: Double) {
        declinationDeg = degrees
    }

    @Synchronized
    fun start(context: Context, handler: Handler?) {
        if (sensorListener != null) return
        val manager = context.getSystemService(Context.SENSOR_SERVICE) as? SensorManager ?: return
        val sensor = manager.getDefaultSensor(Sensor.TYPE_ROTATION_VECTOR)
            ?: manager.getDefaultSensor(Sensor.TYPE_GEOMAGNETIC_ROTATION_VECTOR)
            ?: run {
                Log.w(TAG, "No orientation sensor available")
                return
            }
        val listener = object : SensorEventListener {
            override fun onSensorChanged(event: SensorEvent) = updateHeading(event)

            override fun onAccuracyChanged(sensor: Sensor, accuracy: Int) {
                synchronized(this@HeadingSensorController) {
                    reliable = accuracy != SensorManager.SENSOR_STATUS_UNRELIABLE
                }
            }
        }
        if (!manager.registerListener(listener, sensor, SensorManager.SENSOR_DELAY_GAME, handler)) {
            Log.w(TAG, "Unable to register orientation sensor")
            return
        }
        sensorManager = manager
        sensorListener = listener
        reliable = true
        displayRotation = currentDisplayRotation(context)
        val displays = context.getSystemService(Context.DISPLAY_SERVICE) as? DisplayManager
        val rotationListener = object : DisplayManager.DisplayListener {
            override fun onDisplayAdded(displayId: Int) = Unit
            override fun onDisplayRemoved(displayId: Int) = Unit
            override fun onDisplayChanged(displayId: Int) {
                if (displayId != Display.DEFAULT_DISPLAY) return
                synchronized(this@HeadingSensorController) {
                    val nextRotation = currentDisplayRotation(context)
                    if (nextRotation != displayRotation) {
                        displayRotation = nextRotation
                        resetFilter()
                    }
                }
            }
        }
        displays?.registerDisplayListener(rotationListener, handler)
        displayManager = displays
        displayListener = rotationListener
        resetFilter()
        Log.d(TAG, "Orientation sensor started type=${sensor.type}")
    }

    @Synchronized
    fun stop() {
        val listener = sensorListener ?: return
        sensorManager?.unregisterListener(listener)
        sensorListener = null
        sensorManager = null
        displayListener?.let { displayManager?.unregisterDisplayListener(it) }
        displayListener = null
        displayManager = null
        reliable = true
        resetFilter()
        Log.d(TAG, "Orientation sensor stopped")
    }

    @Synchronized
    private fun updateHeading(event: SensorEvent) {
        if (!reliable || event.values.size < 3) return
        val rotation = FloatArray(9)
        SensorManager.getRotationMatrixFromVector(rotation, event.values)
        val adjusted = FloatArray(9)
        val remapped = when (displayRotation) {
            Surface.ROTATION_90 -> SensorManager.remapCoordinateSystem(
                rotation,
                SensorManager.AXIS_Y,
                SensorManager.AXIS_MINUS_X,
                adjusted,
            )
            Surface.ROTATION_180 -> SensorManager.remapCoordinateSystem(
                rotation,
                SensorManager.AXIS_MINUS_X,
                SensorManager.AXIS_MINUS_Y,
                adjusted,
            )
            Surface.ROTATION_270 -> SensorManager.remapCoordinateSystem(
                rotation,
                SensorManager.AXIS_MINUS_Y,
                SensorManager.AXIS_X,
                adjusted,
            )
            else -> {
                rotation.copyInto(adjusted)
                true
            }
        }
        if (!remapped) return
        val rawHeading = SensorHeading.degrees(adjusted, declinationDeg) ?: return
        val now = SystemClock.elapsedRealtime()
        val smoothedHeading = if (lastHeadingDeg.isNaN()) {
            rawHeading
        } else {
            val delta = ((rawHeading - lastHeadingDeg + 540.0) % 360.0) - 180.0
            val elapsedMs = (now - lastUpdateElapsedMs).coerceIn(1L, 250L)
            val maxStep = (MAX_RATE_DEG_PER_SECOND * elapsedMs / 1000.0).coerceIn(8.0, 45.0)
            normalizeHeading(lastHeadingDeg + delta.coerceIn(-maxStep, maxStep) * FILTER_ALPHA)
        }
        lastUpdateElapsedMs = now
        val delta = if (lastHeadingSentDeg.isNaN()) {
            Double.MAX_VALUE
        } else {
            kotlin.math.abs(((smoothedHeading - lastHeadingSentDeg + 540.0) % 360.0) - 180.0)
        }
        if (now - lastEmitElapsedMs < EMIT_INTERVAL_MS || delta < EMIT_DELTA_DEG) {
            lastHeadingDeg = smoothedHeading
            return
        }
        lastHeadingDeg = smoothedHeading
        lastHeadingSentDeg = smoothedHeading
        lastEmitElapsedMs = now
        onHeadingChanged(smoothedHeading)
    }

    private fun resetFilter() {
        lastHeadingDeg = Double.NaN
        lastHeadingSentDeg = Double.NaN
        lastEmitElapsedMs = 0L
        lastUpdateElapsedMs = 0L
    }

    private fun currentDisplayRotation(context: Context): Int {
        val displays = context.getSystemService(Context.DISPLAY_SERVICE) as? DisplayManager
        return displays?.getDisplay(Display.DEFAULT_DISPLAY)?.rotation ?: Surface.ROTATION_0
    }

    private fun normalizeHeading(value: Double): Double {
        val normalized = value % 360.0
        return if (normalized < 0.0) normalized + 360.0 else normalized
    }

    private companion object {
        const val TAG = "app.felrax"
        const val EMIT_INTERVAL_MS = 100L
        const val EMIT_DELTA_DEG = 0.75
        const val FILTER_ALPHA = 0.35
        const val MAX_RATE_DEG_PER_SECOND = 900.0
    }
}

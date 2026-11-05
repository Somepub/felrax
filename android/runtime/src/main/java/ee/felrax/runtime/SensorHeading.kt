package ee.felrax.runtime

import kotlin.math.atan2

internal object SensorHeading {
    fun degrees(rotation: FloatArray, declination: Double): Double? {
        if (rotation.size != 9 || rotation.any { !it.isFinite() } || !declination.isFinite()) return null

        val east = rotation[1].toDouble()
        val north = rotation[4].toDouble()
        if (east * east + north * north < 0.03) return null

        val heading = Math.toDegrees(atan2(east, north)) + declination
        return ((heading % 360.0) + 360.0) % 360.0
    }
}

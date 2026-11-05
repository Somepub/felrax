package ee.felrax.runtime

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import kotlin.math.cos
import kotlin.math.sin

class SensorHeadingTest {
    @Test
    fun cardinalHeadingsFollowTopEdgeAcrossTilts() {
        for (heading in listOf(0.0, 90.0, 180.0, 270.0)) {
            for (pitch in listOf(-120.0, -75.0, -45.0, 0.0, 45.0, 75.0, 120.0)) {
                val actual = SensorHeading.degrees(rotation(heading, pitch), 0.0)
                val expected = if (kotlin.math.abs(pitch) > 90.0) {
                    (heading + 180.0) % 360.0
                } else {
                    heading
                }
                assertEquals("heading=$heading pitch=$pitch", expected, actual ?: Double.NaN, 0.001)
            }
        }
    }

    @Test
    fun trueNorthCorrectionWrapsAtNorth() {
        assertEquals(5.0, SensorHeading.degrees(rotation(355.0, 0.0), 10.0) ?: Double.NaN, 0.001)
        assertEquals(355.0, SensorHeading.degrees(rotation(5.0, 75.0), -10.0) ?: Double.NaN, 0.001)
    }

    @Test
    fun nearlyVerticalTopEdgeDoesNotReplaceLastStableHeading() {
        for (heading in listOf(0.0, 90.0, 180.0, 270.0)) {
            for (pitch in listOf(-95.0, -90.0, -85.0, 85.0, 90.0, 95.0)) {
                assertNull(SensorHeading.degrees(rotation(heading, pitch), 0.0))
            }
        }
    }

    @Test
    fun rejectsMissingOrInvalidOrientation() {
        assertNull(SensorHeading.degrees(FloatArray(9), 0.0))
        assertNull(SensorHeading.degrees(FloatArray(3), 0.0))
        assertNull(SensorHeading.degrees(rotation(0.0, 0.0).apply { this[1] = Float.NaN }, 0.0))
        assertNull(SensorHeading.degrees(rotation(0.0, 0.0), Double.NaN))
    }

    private fun rotation(heading: Double, pitch: Double): FloatArray {
        val a = Math.toRadians(heading)
        val p = Math.toRadians(pitch)
        return floatArrayOf(
            cos(a).toFloat(), (sin(a) * cos(p)).toFloat(), (-sin(a) * sin(p)).toFloat(),
            -sin(a).toFloat(), (cos(a) * cos(p)).toFloat(), (-cos(a) * sin(p)).toFloat(),
            0f, sin(p).toFloat(), cos(p).toFloat(),
        )
    }
}

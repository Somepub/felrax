package ee.felrax.runtime

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class LocationCadenceControllerTest {
    @Test
    fun missingSubscriptionIsRetriedOnNextHealthCheck() {
        assertTrue(LocationCadenceController.needsSubscriptionRefresh(null, 5_000, 60_000))
    }

    @Test
    fun freshFixOrRegistrationResetsTheSilenceWindow() {
        assertFalse(LocationCadenceController.needsSubscriptionRefresh(20_000, 199_999, 1_000))
        assertTrue(LocationCadenceController.needsSubscriptionRefresh(20_000, 200_000, 1_000))
        assertFalse(LocationCadenceController.needsSubscriptionRefresh(200_000, 205_000, 1_000))
    }

    @Test
    fun batterySaverKeepsItsLongAcquisitionInterval() {
        val interval = LocationCadenceController().acquisitionInterval(
            LocationCadenceController.POWER_MODE_BATTERY_SAVER, 300_000, false,
        )
        assertFalse(LocationCadenceController.needsSubscriptionRefresh(0, 899_999, interval))
        assertTrue(LocationCadenceController.needsSubscriptionRefresh(0, 900_000, interval))
    }
}

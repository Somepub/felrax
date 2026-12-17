package ee.felrax.runtime

internal const val GNSS_PROVIDER_ID = 1
internal const val NETWORK_PROVIDER_ID = 2

internal object NativeLocationDispatcher {
    fun locationChanged(
        latitude: Double,
        longitude: Double,
        accuracy: Double,
        altitude: Double,
        speed: Double,
        bearing: Double,
        provider: Int,
        timestamp: Long,
        elapsedRealtimeNs: Long,
    ) {
        when (provider) {
            GNSS_PROVIDER_ID -> LocationProvider.nativeOnGnssLocationChanged(
                latitude, longitude, accuracy, altitude, speed, bearing, timestamp, elapsedRealtimeNs,
            )
            NETWORK_PROVIDER_ID -> LocationProvider.nativeOnNetworkLocationChanged(
                latitude, longitude, accuracy, altitude, speed, bearing, timestamp, elapsedRealtimeNs,
            )
        }
    }

    fun providerStatus(
        provider: Int,
        state: Int,
        usedInFix: Int,
        satelliteCount: Int,
        providerEnabled: Boolean,
    ) {
        when (provider) {
            GNSS_PROVIDER_ID -> LocationProvider.nativeOnGnssStatus(
                state, usedInFix, satelliteCount, providerEnabled,
            )
            NETWORK_PROVIDER_ID -> LocationProvider.nativeOnNetworkStatus(state, providerEnabled)
        }
    }
}

package ee.felrax.runtime

enum class FelraxIngressSource(val wireName: String) {
    STREAM("stream"),
    HISTORY("history"),
    ROUTE_HISTORY("route-history"),
    SNAPSHOT("snapshot"),
    ARCHIVE("archive"),
    CACHE("cache"),
    CONTROL("control"),
}

data class FelraxTransportGroup(
    val id: String,
    val name: String,
)

data class FelraxServerAccess(
    val groups: List<String> = emptyList(),
    val deviceKey: String = "",
    val deviceAuth: String = "",
)

data class FelraxTransportStatus(
    val id: String,
    val connected: Boolean,
    val generation: Long,
    val detail: String?,
)

interface FelraxTransportSession {
    fun receive(envelope: ByteArray, source: FelraxIngressSource = FelraxIngressSource.STREAM)
    fun receiveAll(envelopes: List<ByteArray>, source: FelraxIngressSource) {
        envelopes.forEach { receive(it, source) }
    }
    fun serverAccess(): FelraxServerAccess = FelraxServerAccess()
    fun connected()
    fun disconnected(detail: String? = null)
    fun replayStatus(active: Boolean, scanned: Long, total: Long)
    fun replayStatusWithServerTotal(active: Boolean, scanned: Long, total: Long, serverTotal: Long) {
        replayStatus(active, scanned, total)
    }
}

interface FelraxTransport : AutoCloseable {
    val id: String
    fun start(session: FelraxTransportSession)
    fun send(envelope: ByteArray)
    fun requestRouteHistory() {}
    fun groupsChanged(groups: List<FelraxTransportGroup>) {}
    override fun close()
}

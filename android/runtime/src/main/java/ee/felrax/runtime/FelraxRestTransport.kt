package ee.felrax.runtime

import android.util.Base64
import android.util.Log
import felrax_discovery.FelraxDiscovery
import felrax_message.FelraxMessage
import org.json.JSONObject
import java.net.HttpURLConnection
import java.net.URI
import java.net.URLEncoder
import java.nio.charset.StandardCharsets
import java.util.ArrayDeque
import java.io.File
import java.io.FileOutputStream
import java.util.LinkedHashMap
import java.util.LinkedHashSet
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicLong

class FelraxRestTransport(
    serverUrl: String,
    override val id: String = "rest",
    private val cacheFile: File? = null,
) : FelraxTransport {
    private val endpoint = serverUrl.trim().trimEnd('/')
    private val routeHistoryFile = cacheFile?.let { File(it.parentFile, "route-replay.json") }
    private val active = AtomicBoolean(false)
    private val outboundIds = LinkedHashSet<String>()
    private val outboundOrder = ArrayDeque<String>()
    private val inboundIds = LinkedHashSet<String>()
    private val inboundOrder = ArrayDeque<String>()
    private val connectionGeneration = AtomicLong(0L)
    private val routeHistoryRequested = AtomicBoolean(false)
    @Volatile private var session: FelraxTransportSession? = null
    @Volatile private var receiveThread: Thread? = null
    @Volatile private var routeHistoryThread: Thread? = null
    @Volatile private var activeConnection: HttpURLConnection? = null
    @Volatile private var serverAccess: FelraxServerAccess? = null
    @Volatile private var serverAccessAt = 0L

    init {
        val scheme = URI(endpoint).scheme
        require(scheme == "http" || scheme == "https") {
            "Felrax REST URL must use HTTP or HTTPS"
        }
    }

    override fun start(session: FelraxTransportSession) {
        check(active.compareAndSet(false, true)) { "Felrax REST transport is already active" }
        this.session = session
        val generation = connectionGeneration.incrementAndGet()
        receiveThread = Thread({ receiveLoop(generation) }, "felrax-rest-rx").apply {
            isDaemon = true
            start()
        }
        Log.i(TAG, "REST transport starting endpoint=$endpoint")
    }

    override fun groupsChanged(groups: List<FelraxTransportGroup>) {
        serverAccess = null
    }

    private fun currentServerAccess(): FelraxServerAccess {
        val cached = serverAccess
        val now = System.currentTimeMillis()
        if (cached != null && now - serverAccessAt < SERVER_ACCESS_REFRESH_MILLIS) return cached
        val fresh = session?.serverAccess() ?: FelraxServerAccess()
        serverAccess = fresh
        serverAccessAt = now
        return fresh
    }

    override fun requestRouteHistory() {
        if (!active.get() || routeHistoryFile == null) return
        if (!routeHistoryRequested.compareAndSet(false, true)) return
        val generation = connectionGeneration.get()
        routeHistoryThread = Thread({ routeHistoryLoop(generation) }, "felrax-route-history").apply {
            isDaemon = true
            start()
        }
    }

    override fun send(envelope: ByteArray) {
        val messageId = envelopeId(envelope)
        if (messageId != null) rememberOutbound(messageId)
        val generation = connectionGeneration.get()
        var retryAttempt = 0
        while (active.get() && connectionGeneration.get() == generation) {
            try {
                request("POST", "$endpoint/v1/envelopes", envelope, "application/x-protobuf")
                session?.connected()
                Log.d(TAG, "REST TX id=${messageId?.take(8) ?: "unknown"} env=${envelope.size}B")
                return
            } catch (error: Throwable) {
                if (!isCurrent(generation)) return
                session?.disconnected(error.message)
                Log.w(TAG, "REST send failed; retrying", error)
                retryAttempt = sleepRetry(retryAttempt)
            }
        }
    }

    override fun close() {
        if (!active.compareAndSet(true, false)) return
        connectionGeneration.incrementAndGet()
        activeConnection?.disconnect()
        activeConnection = null
        receiveThread?.interrupt()
        receiveThread = null
        routeHistoryThread?.interrupt()
        routeHistoryThread = null
        routeHistoryRequested.set(false)
        session?.disconnected("stopped")
        session = null
        synchronized(outboundIds) {
            outboundIds.clear()
            outboundOrder.clear()
            inboundIds.clear()
            inboundOrder.clear()
        }
    }

    private fun receiveLoop(generation: Long) {
        val cached = loadReplayCache()
        var cursor = cached?.cursor ?: 0L
        var storeId = cached?.storeId ?: ""
        var history = true
        var discardedHistory = 0
        var retryAttempt = 0
        var scanned = 0L
        var cachedSnapshotDelivered = false
        val discoverySnapshot = DiscoverySnapshot()
        cached?.snapshotList?.forEach {
            val bytes = it.toByteArray()
            if (isLiveHistoryEnvelope(bytes)) discoverySnapshot.push(bytes)
        }
        session?.replayStatus(true, 0L, 0L)
        while (isCurrent(generation)) {
            try {
                val route = if (history) "v1/envelopes" else "v1/live"
                val query = query(
                    "afterCursor" to cursor.toString(),
                    "limit" to FETCH_LIMIT.toString(),
                    "maxBytes" to MAX_BYTES.toString(),
                    "waitMs" to WAIT_MILLIS.toString(),
                    "excludeRetainedStateHistory" to history.toString(),
                )
                val page = JSONObject(
                    request("GET", "$endpoint/$route?$query").toString(Charsets.UTF_8),
                )
                session?.connected()
                retryAttempt = 0
                val nextStoreId = page.getString("storeId")
                if (storeId.isNotEmpty() && nextStoreId != storeId) {
                    storeId = nextStoreId
                    cursor = 0
                    history = true
                    scanned = 0L
                    cachedSnapshotDelivered = false
                    discoverySnapshot.clear()
                    continue
                }
                storeId = nextStoreId
                if (!cachedSnapshotDelivered) {
                    discoverySnapshot.values().forEach { deliverInbound(it, FelraxIngressSource.CACHE) }
                    cachedSnapshotDelivered = true
                }
                val items = page.getJSONArray("items")
                val cursorBeforePage = cursor
                for (index in 0 until items.length()) {
                    val item = items.getJSONObject(index)
                    cursor = maxOf(cursor, item.getLong("cursor"))
                    scanned += 1
                    val bytes = Base64.decode(item.getString("bytes"), Base64.DEFAULT)
                    if (history && isDiscovery(bytes)) {
                        if (isLiveHistoryEnvelope(bytes)) discoverySnapshot.push(bytes)
                        else discardedHistory += 1
                        continue
                    }
                    deliverInbound(bytes, if (history) FelraxIngressSource.HISTORY else FelraxIngressSource.STREAM)
                }
                if (history && page.getBoolean("hasMore") && cursor == cursorBeforePage) {
                    Log.w(TAG, "REST history page made no cursor progress at $cursor")
                    retryAttempt = sleepRetry(retryAttempt)
                    continue
                }
                if (history) session?.replayStatusWithServerTotal(
                    true,
                    scanned,
                    page.getLong("highWatermark"),
                    page.optLong("messageCount", 0L),
                )
                if (history && (!page.getBoolean("hasMore") || cursor >= page.getLong("highWatermark"))) {
                    history = false
                    discoverySnapshot.values().forEach { deliverInbound(it, FelraxIngressSource.HISTORY) }
                    saveReplayCache(
                        FelraxMessage.ReplayCache.newBuilder()
                            .setStoreId(storeId)
                            .setCursor(cursor)
                            .addAllSnapshot(discoverySnapshot.values().mapNotNull { runCatching { FelraxMessage.Envelope.parseFrom(it) }.getOrNull() })
                            .setDiscoverySchemaVersion(DISCOVERY_CACHE_SCHEMA_VERSION)
                            .build(),
                    )
                    session?.replayStatusWithServerTotal(
                        false,
                        scanned,
                        page.getLong("highWatermark"),
                        page.optLong("messageCount", 0L),
                    )
                    Log.i(
                        TAG,
                        "REST history sync complete cursor=$cursor scanned=$scanned discarded=$discardedHistory",
                    )
                }
            } catch (error: Throwable) {
                if (!isCurrent(generation)) return
                session?.disconnected(error.message)
                Log.w(TAG, "REST receive failed; reconnecting", error)
                retryAttempt = sleepRetry(retryAttempt)
            }
        }
    }

    private fun routeHistoryLoop(generation: Long) {
        val file = routeHistoryFile ?: return
        val checkpoint = loadRouteHistoryCheckpoint(file)
        var cursor = checkpoint.first
        var storeId = checkpoint.second
        var retryAttempt = 0
        Log.i(TAG, "REST route history backfill starting cursor=$cursor")
        while (isCurrent(generation)) {
            try {
                val query = query(
                    "afterCursor" to cursor.toString(),
                    "limit" to FETCH_LIMIT.toString(),
                    "maxBytes" to MAX_BYTES.toString(),
                    "waitMs" to "0",
                    "retainedStateOnly" to "true",
                )
                val page = JSONObject(
                    request("GET", "$endpoint/v1/envelopes?$query").toString(Charsets.UTF_8),
                )
                val nextStoreId = page.getString("storeId")
                if (storeId.isNotEmpty() && nextStoreId != storeId) {
                    Log.i(TAG, "REST route history store changed; restarting backfill")
                    cursor = 0L
                }
                storeId = nextStoreId
                val items = page.getJSONArray("items")
                val cursorBeforePage = cursor
                for (index in 0 until items.length()) {
                    val item = items.getJSONObject(index)
                    cursor = maxOf(cursor, item.getLong("cursor"))
                    val bytes = Base64.decode(item.getString("bytes"), Base64.DEFAULT)
                    if (!isDiscovery(bytes)) {
                        deliverInbound(bytes, FelraxIngressSource.ROUTE_HISTORY)
                    }
                }
                saveRouteHistoryCheckpoint(file, cursor, storeId)
                if (page.getBoolean("hasMore") && cursor == cursorBeforePage) {
                    Log.w(TAG, "REST route history page made no cursor progress at $cursor")
                    retryAttempt = sleepRetry(retryAttempt)
                    continue
                }
                if (!page.getBoolean("hasMore") || cursor >= page.getLong("highWatermark")) {
                    Log.i(TAG, "REST route history backfill complete cursor=$cursor")
                    return
                }
                retryAttempt = 0
            } catch (error: Throwable) {
                if (!isCurrent(generation)) return
                Log.w(TAG, "REST route history backfill unavailable; retrying", error)
                retryAttempt = sleepRetry(retryAttempt)
            }
        }
    }

    private fun deliverInbound(bytes: ByteArray, source: FelraxIngressSource) {
        val messageId = envelopeId(bytes)
        if (source != FelraxIngressSource.ROUTE_HISTORY && messageId != null && consumeOutbound(messageId)) return
        if (source != FelraxIngressSource.ROUTE_HISTORY && messageId != null && !rememberInbound(messageId)) {
            Log.d(TAG, "REST RX duplicate id=${messageId.take(8)} skipped")
            return
        }
        session?.receive(bytes, source)
        Log.d(TAG, "REST RX id=${messageId?.take(8) ?: "unknown"} source=${source.wireName} env=${bytes.size}B")
    }

    private fun isCurrent(generation: Long): Boolean =
        active.get() && connectionGeneration.get() == generation

    private fun request(
        method: String,
        url: String,
        body: ByteArray? = null,
        contentType: String? = null,
    ): ByteArray {
        val connection = URI(url).toURL().openConnection() as HttpURLConnection
        activeConnection = connection
        try {
            connection.requestMethod = method
            connection.connectTimeout = CONNECT_TIMEOUT_MILLIS
            connection.readTimeout = READ_TIMEOUT_MILLIS
            connection.setRequestProperty("Accept", "application/json")
            val access = currentServerAccess()
            connection.setRequestProperty("x-felrax-groups", access.groups.joinToString(","))
            if (access.deviceKey.isNotEmpty()) {
                connection.setRequestProperty("x-felrax-device-key", access.deviceKey)
                connection.setRequestProperty("x-felrax-device-auth", access.deviceAuth)
            }
            if (body != null) {
                connection.doOutput = true
                contentType?.let { connection.setRequestProperty("Content-Type", it) }
                connection.outputStream.use { it.write(body) }
            }
            val code = connection.responseCode
            val response = if (code in 200..299) connection.inputStream else connection.errorStream
            val bytes = response?.use { it.readBytes() } ?: ByteArray(0)
            if (code !in 200..299) {
                throw IllegalStateException("HTTP $code: ${bytes.toString(Charsets.UTF_8)}")
            }
            return bytes
        } finally {
            if (activeConnection === connection) activeConnection = null
            connection.disconnect()
        }
    }

    private fun query(vararg values: Pair<String, String>): String = values.joinToString("&") {
        "${URLEncoder.encode(it.first, StandardCharsets.UTF_8.name())}=" +
            URLEncoder.encode(it.second, StandardCharsets.UTF_8.name())
    }

    private fun rememberOutbound(id: String) {
        synchronized(outboundIds) {
            if (!outboundIds.add(id)) return
            outboundOrder.addLast(id)
            while (outboundOrder.size > OUTBOUND_ID_CAPACITY) {
                outboundIds.remove(outboundOrder.removeFirst())
            }
        }
    }

    private fun consumeOutbound(id: String): Boolean = synchronized(outboundIds) {
        if (!outboundIds.remove(id)) return@synchronized false
        outboundOrder.remove(id)
        true
    }

    private fun rememberInbound(id: String): Boolean = synchronized(inboundIds) {
        if (!inboundIds.add(id)) return@synchronized false
        inboundOrder.addLast(id)
        while (inboundOrder.size > INBOUND_ID_CAPACITY) {
            inboundIds.remove(inboundOrder.removeFirst())
        }
        true
    }

    private fun envelopeId(bytes: ByteArray): String? = runCatching {
        val id = FelraxMessage.Envelope.parseFrom(bytes).transportUid.toByteArray()
        id.joinToString("") {
            (it.toInt() and 0xff).toString(16).padStart(2, '0')
        }
    }.getOrNull()

    private fun isDiscovery(bytes: ByteArray): Boolean = runCatching {
        FelraxMessage.Envelope.parseFrom(bytes).hasDiscovery()
    }.getOrDefault(false)

    private fun discoveryKeys(bytes: ByteArray): List<String> = runCatching {
        val envelope = FelraxMessage.Envelope.parseFrom(bytes)
        if (!envelope.hasDiscovery()) return@runCatching emptyList()
        val packet = FelraxDiscovery.DiscoveryPacket.parseFrom(envelope.discovery.packet)
        when (packet.bodyCase) {
            FelraxDiscovery.DiscoveryPacket.BodyCase.ANNOUNCEMENT ->
                listOf("announcement:${hexId(packet.announcement.signingPublicKey.toByteArray())}")
            FelraxDiscovery.DiscoveryPacket.BodyCase.PRESENCE -> packet.presence.groupIdsList.map {
                "presence:${hexId(it.toByteArray())}:${hexId(packet.presence.memberId.toByteArray())}"
            }
            FelraxDiscovery.DiscoveryPacket.BodyCase.INVITE ->
                listOf("invite:${hexId(packet.invite.inviteId.toByteArray())}")
            FelraxDiscovery.DiscoveryPacket.BodyCase.INVITE_DECISION -> listOf(
                "invite-decision:${hexId(packet.inviteDecision.inviteId.toByteArray())}:" +
                    hexId(packet.inviteDecision.signingPublicKey.toByteArray()),
            )
            FelraxDiscovery.DiscoveryPacket.BodyCase.GROUP_EVENT -> listOf(
                "group-event:${hexId(packet.groupEvent.groupId.toByteArray())}:" +
                    "${packet.groupEvent.eventTypeValue}:" +
                    hexId(packet.groupEvent.senderSigningPublicKey.toByteArray()) + ":" +
                    "${packet.groupEvent.occurredAt}:" +
                    hexId(packet.groupEvent.signature.toByteArray()),
            )
            FelraxDiscovery.DiscoveryPacket.BodyCase.SEALED -> listOf(
                "sealed:${hexId(packet.sealed.targetSigningPublicKey.toByteArray())}" +
                    "${hexId(packet.sealed.groupId.toByteArray())}:" +
                    hexId(packet.sealed.packetId.toByteArray()),
            )
            FelraxDiscovery.DiscoveryPacket.BodyCase.BODY_NOT_SET -> emptyList()
        }
    }.getOrDefault(emptyList())

    private fun hexId(bytes: ByteArray): String = bytes.joinToString("") {
        (it.toInt() and 0xff).toString(16).padStart(2, '0')
    }

    private fun loadReplayCache(): FelraxMessage.ReplayCache? = cacheFile
        ?.let { file ->
            sequenceOf(file, File(file.parentFile, "${file.name}.bak"))
                .firstNotNullOfOrNull { candidate ->
                    candidate.takeIf { it.isFile }
                        ?.let { runCatching { FelraxMessage.ReplayCache.parseFrom(it.readBytes()) }.getOrNull() }
                }
        }
        ?.takeIf { it.discoverySchemaVersion == DISCOVERY_CACHE_SCHEMA_VERSION }

    private fun loadRouteHistoryCheckpoint(file: File): Pair<Long, String> {
        val candidate = sequenceOf(file, File(file.parentFile, "${file.name}.bak"))
            .firstOrNull { it.isFile }
            ?: return 0L to ""
        return runCatching {
            val value = JSONObject(candidate.readText())
            value.optLong("cursor", 0L) to value.optString("storeId", "")
        }.getOrDefault(0L to "")
    }

    private fun saveRouteHistoryCheckpoint(file: File, cursor: Long, storeId: String) {
        runCatching {
            file.parentFile?.mkdirs()
            val temporary = File(file.parentFile, "${file.name}.tmp")
            temporary.writeText(JSONObject().put("cursor", cursor).put("storeId", storeId).toString())
            val backup = File(file.parentFile, "${file.name}.bak")
            if (file.exists()) {
                if (backup.exists()) check(backup.delete()) { "unable to replace route checkpoint backup" }
                check(file.renameTo(backup)) { "unable to backup route checkpoint" }
            }
            if (!temporary.renameTo(file)) {
                if (backup.exists()) backup.renameTo(file)
                error("unable to install route checkpoint")
            }
        }.onFailure { Log.w(TAG, "Unable to save route history checkpoint", it) }
    }

    private fun saveReplayCache(cache: FelraxMessage.ReplayCache) {
        val file = cacheFile ?: return
        runCatching {
            file.parentFile?.mkdirs()
            val temporary = File(file.parentFile, "${file.name}.tmp")
            FileOutputStream(temporary).use { output ->
                output.write(cache.toByteArray())
                output.fd.sync()
            }
            val backup = File(file.parentFile, "${file.name}.bak")
            val hadExisting = file.exists()
            if (hadExisting) {
                if (backup.exists()) check(backup.delete()) { "unable to replace replay cache backup" }
                check(file.renameTo(backup)) { "unable to backup replay cache" }
            }
            if (!temporary.renameTo(file)) {
                if (hadExisting) backup.renameTo(file)
                error("unable to install replay cache")
            }
        }.onFailure { Log.w(TAG, "Unable to save REST replay cache", it) }
    }

    private inner class DiscoverySnapshot {
        private val entries = LinkedHashMap<String, ByteArray>()

        fun push(bytes: ByteArray) {
            discoveryKeys(bytes).forEach { entries[it] = bytes.copyOf() }
        }

        fun values(): List<ByteArray> = entries.toSortedMap().values
            .distinctBy { envelopeId(it) }

        fun clear() = entries.clear()
    }

    private fun isLiveHistoryEnvelope(bytes: ByteArray): Boolean = runCatching {
        val envelope = FelraxMessage.Envelope.parseFrom(bytes)
        if (!envelope.hasDiscovery()) return@runCatching true
        val packet = FelraxDiscovery.DiscoveryPacket.parseFrom(envelope.discovery.packet)
        val expiresAt = when (packet.bodyCase) {
            FelraxDiscovery.DiscoveryPacket.BodyCase.ANNOUNCEMENT -> packet.announcement.expiresAt
            FelraxDiscovery.DiscoveryPacket.BodyCase.PRESENCE -> packet.presence.expiresAt
            FelraxDiscovery.DiscoveryPacket.BodyCase.INVITE -> packet.invite.expiresAt
            FelraxDiscovery.DiscoveryPacket.BodyCase.INVITE_DECISION ->
                packet.inviteDecision.expiresAt
            FelraxDiscovery.DiscoveryPacket.BodyCase.GROUP_EVENT -> packet.groupEvent.expiresAt
            FelraxDiscovery.DiscoveryPacket.BodyCase.SEALED -> packet.sealed.expiresAt
            FelraxDiscovery.DiscoveryPacket.BodyCase.BODY_NOT_SET -> return@runCatching false
        }
        expiresAt >= System.currentTimeMillis() / 1_000
    }.getOrDefault(false)

    private fun sleepRetry(previousAttempt: Int): Int {
        val attempt = (previousAttempt + 1).coerceAtMost(6)
        val delay = (1L shl (attempt - 1)).coerceAtMost(30L) * 1_000L
        try {
            Thread.sleep(delay)
        } catch (_: InterruptedException) {
            Thread.currentThread().interrupt()
        }
        return attempt
    }

    private companion object {
        const val TAG = "felrax-transport"
        const val FETCH_LIMIT = 1_000
        const val MAX_BYTES = 256 * 1024
        const val WAIT_MILLIS = 25_000
        const val CONNECT_TIMEOUT_MILLIS = 5_000
        const val READ_TIMEOUT_MILLIS = 35_000
        const val OUTBOUND_ID_CAPACITY = 4_096
        const val SERVER_ACCESS_REFRESH_MILLIS = 60L * 60L * 1_000L
        const val INBOUND_ID_CAPACITY = 16_384
        const val DISCOVERY_CACHE_SCHEMA_VERSION = 2
    }
}

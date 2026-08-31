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
import java.util.LinkedHashSet
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicLong

class FelraxRestTransport(
    serverUrl: String,
    override val id: String = "rest",
) : FelraxTransport {
    private val endpoint = serverUrl.trim().trimEnd('/')
    private val active = AtomicBoolean(false)
    private val outboundIds = LinkedHashSet<String>()
    private val outboundOrder = ArrayDeque<String>()
    private val inboundIds = LinkedHashSet<String>()
    private val inboundOrder = ArrayDeque<String>()
    private val connectionGeneration = AtomicLong(0L)
    @Volatile private var session: FelraxTransportSession? = null
    @Volatile private var receiveThread: Thread? = null
    @Volatile private var activeConnection: HttpURLConnection? = null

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
        var cursor = 0L
        var storeId = ""
        var history = true
        var discardedHistory = 0
        var retryAttempt = 0
        while (isCurrent(generation)) {
            try {
                val route = if (history) "v1/envelopes" else "v1/live"
                val query = query(
                    "afterCursor" to cursor.toString(),
                    "limit" to FETCH_LIMIT.toString(),
                    "maxBytes" to MAX_BYTES.toString(),
                    "waitMs" to WAIT_MILLIS.toString(),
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
                    continue
                }
                storeId = nextStoreId
                val items = page.getJSONArray("items")
                for (index in 0 until items.length()) {
                    val item = items.getJSONObject(index)
                    cursor = maxOf(cursor, item.getLong("cursor"))
                    val bytes = Base64.decode(item.getString("bytes"), Base64.DEFAULT)
                    val messageId = envelopeId(bytes)
                    if (messageId != null && consumeOutbound(messageId)) continue
                    if (messageId != null && !rememberInbound(messageId)) {
                        Log.d(TAG, "REST RX duplicate id=${messageId.take(8)} skipped")
                        continue
                    }
                    if (history && !isLiveHistoryEnvelope(bytes)) {
                        discardedHistory += 1
                        continue
                    }
                    session?.receive(
                        bytes,
                        if (history) FelraxIngressSource.HISTORY else FelraxIngressSource.STREAM,
                    )
                    Log.d(
                        TAG,
                        "REST RX id=${messageId?.take(8) ?: "unknown"} " +
                            "source=${if (history) "history" else "stream"} env=${bytes.size}B",
                    )
                }
                if (history && (!page.getBoolean("hasMore") || cursor >= page.getLong("highWatermark"))) {
                    history = false
                    Log.i(
                        TAG,
                        "REST history sync complete cursor=$cursor discarded=$discardedHistory",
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

    private fun isLiveHistoryEnvelope(bytes: ByteArray): Boolean = runCatching {
        val envelope = FelraxMessage.Envelope.parseFrom(bytes)
        if (!envelope.hasDiscovery()) return@runCatching true
        val packet = FelraxDiscovery.DiscoveryPacket.parseFrom(envelope.discovery.packet)
        val expiresAt = when (packet.bodyCase) {
            FelraxDiscovery.DiscoveryPacket.BodyCase.ANNOUNCEMENT -> packet.announcement.expiresAt
            FelraxDiscovery.DiscoveryPacket.BodyCase.PRESENCE -> packet.presence.expiresAt
            FelraxDiscovery.DiscoveryPacket.BodyCase.KEY_PACKAGE_REQUEST ->
                packet.keyPackageRequest.expiresAt
            FelraxDiscovery.DiscoveryPacket.BodyCase.KEY_PACKAGE_RESPONSE ->
                packet.keyPackageResponse.expiresAt
            FelraxDiscovery.DiscoveryPacket.BodyCase.INVITE -> packet.invite.expiresAt
            FelraxDiscovery.DiscoveryPacket.BodyCase.INVITE_DECISION ->
                packet.inviteDecision.expiresAt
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
        const val INBOUND_ID_CAPACITY = 16_384
    }
}

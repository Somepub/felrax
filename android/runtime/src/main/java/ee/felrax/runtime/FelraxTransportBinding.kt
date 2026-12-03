package ee.felrax.runtime

import android.util.Base64
import android.util.Log
import org.json.JSONArray
import org.json.JSONObject
import java.util.UUID
import java.util.concurrent.Executors
import java.util.concurrent.RejectedExecutionException
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicLong
import java.util.concurrent.atomic.AtomicReference

internal class FelraxTransportBinding(
    private val transport: FelraxTransport,
) : AutoCloseable {
    private val pluginId = "felrax.transport.${transport.id}"
    private val busHandle = System.nanoTime()
    private val active = AtomicBoolean(false)
    private val connected = AtomicBoolean(false)
    private val generation = AtomicLong(0)
    private val detail = AtomicReference<String?>(null)
    private val requestSequence = AtomicLong(0)
    private val sendExecutor = Executors.newSingleThreadExecutor { runnable ->
        Thread(runnable, "felrax-transport-tx-${transport.id}").apply { isDaemon = true }
    }
    private var sessionId = 0L
    private var eventThread: Thread? = null
    private val groups = linkedMapOf<String, FelraxTransportGroup>()

    private val session = object : FelraxTransportSession {
        override fun receive(envelope: ByteArray, source: FelraxIngressSource) {
            check(active.get()) { "Felrax transport ${transport.id} is not active" }
            request(
                "sendNetworkEnvelope",
                JSONObject()
                    .put("dataBase64", Base64.encodeToString(envelope, Base64.NO_WRAP))
                    .put("source", source.wireName),
            )
        }

        override fun receiveAll(envelopes: List<ByteArray>, source: FelraxIngressSource) {
            check(active.get()) { "Felrax transport ${transport.id} is not active" }
            var batch = JSONArray()
            var batchBytes = 0
            val flush = {
                if (batch.length() > 0) {
                    request(
                        "sendNetworkEnvelopes",
                        JSONObject().put("dataBase64", batch).put("source", source.wireName),
                    )
                    batch = JSONArray()
                    batchBytes = 0
                }
            }
            for (envelope in envelopes) {
                batch.put(Base64.encodeToString(envelope, Base64.NO_WRAP))
                batchBytes += envelope.size
                if (batch.length() >= RECEIVE_BATCH_ENVELOPES || batchBytes >= RECEIVE_BATCH_BYTES) {
                    flush()
                }
            }
            flush()
        }

        override fun serverAccess(): FelraxServerAccess {
            check(active.get()) { "Felrax transport ${transport.id} is not active" }
            val access = request("serverAccess")
            val groups = access.optJSONArray("groups") ?: JSONArray()
            return FelraxServerAccess(
                groups = (0 until groups.length()).map(groups::getString),
                deviceKey = access.optString("deviceKey"),
                deviceAuth = access.optString("deviceAuth"),
            )
        }

        override fun connected() {
            val changed = connected.compareAndSet(false, true)
            if (changed) generation.incrementAndGet()
            detail.set(null)
            if (changed) {
                Log.i(TAG, "Transport connected id=${transport.id} generation=${generation.get()}")
            }
        }

        override fun disconnected(detail: String?) {
            val changed = connected.compareAndSet(true, false)
            this@FelraxTransportBinding.detail.set(detail)
            if (changed) {
                Log.w(TAG, "Transport disconnected id=${transport.id} detail=${detail ?: "none"}")
            }
        }

        override fun replayStatus(active: Boolean, scanned: Long, total: Long) {
            replayStatusWithServerTotal(active, scanned, total, total)
        }

        override fun replayStatusWithServerTotal(active: Boolean, scanned: Long, total: Long, serverTotal: Long) {
            check(this@FelraxTransportBinding.active.get()) {
                "Felrax transport ${transport.id} is not active"
            }
            request(
                "reportReplayStatus",
                JSONObject()
                    .put("active", active)
                    .put("scanned", scanned)
                    .put("total", total)
                    .put("serverTotal", serverTotal),
            )
        }
    }

    fun start() {
        check(active.compareAndSet(false, true)) { "Transport ${transport.id} is already active" }
        check(FelraxNative.registerTrustedTransport(pluginId)) {
            "Unable to register Felrax transport ${transport.id}"
        }
        val response = requestRaw(
            JSONObject()
                .put("requestId", UUID.randomUUID().toString())
                .put("type", "connect")
                .put("pluginId", pluginId)
                .put("apiVersion", 1)
                .put("capabilities", JSONArray(listOf("network.transport", "groups.read"))),
            false,
        )
        sessionId = response.getLong("sessionId")
        val subscribed = request(
            "subscribe",
            JSONObject()
                .put("groups", true)
                .put("network", true)
                .put("includeSnapshot", true),
        )
        subscribed.optJSONArray("groups")?.let(::replaceGroups)
        transport.start(session)
        transport.groupsChanged(synchronized(groups) { groups.values.toList() })
        eventThread = Thread(::pumpEvents, "felrax-transport-events-${transport.id}").apply {
            isDaemon = true
            start()
        }
    }

    fun status(): FelraxTransportStatus = FelraxTransportStatus(
        id = transport.id,
        connected = connected.get(),
        generation = generation.get(),
        detail = detail.get(),
    )

    fun requestRouteHistory() {
        if (active.get()) {
            transport.requestRouteHistory()
        }
    }

    private fun pumpEvents() {
        var heartbeatAt = System.nanoTime()
        var failures = 0
        while (active.get()) {
            try {
                FelraxNative.waitPluginEvent(busHandle, sessionId, 30_000)?.let(::handleEvent)
                if (System.nanoTime() - heartbeatAt >= HEARTBEAT_NANOS) {
                    request("heartbeat")
                    heartbeatAt = System.nanoTime()
                }
                failures = 0
            } catch (error: InterruptedException) {
                Thread.currentThread().interrupt()
                return
            } catch (error: Throwable) {
                if (active.get()) {
                    failures++
                    detail.set(error.message)
                    Log.w(TAG, "Transport event pump failed id=${transport.id}", error)
                    val backoff = (250L shl failures.coerceAtMost(6)).coerceAtMost(15_000L)
                    try {
                        Thread.sleep(backoff)
                    } catch (_: InterruptedException) {
                        Thread.currentThread().interrupt()
                        return
                    }
                }
            }
        }
    }

    private fun handleEvent(bytes: ByteArray) {
        val event = JSONObject(bytes.toString(Charsets.UTF_8))
        when (event.optString("type")) {
            "networkEnvelope" -> {
                val envelope = Base64.decode(event.getString("dataBase64"), Base64.NO_WRAP)
                try {
                    sendExecutor.execute {
                        try {
                            transport.send(envelope)
                        } catch (error: Throwable) {
                            session.disconnected(error.message)
                            Log.w(TAG, "Transport send failed id=${transport.id}", error)
                        }
                    }
                } catch (_: RejectedExecutionException) {
                }
            }
            "groupAdded", "groupUpdated" -> {
                val group = event.getJSONObject("group").toTransportGroup()
                synchronized(groups) { groups[group.id] = group }
                transport.groupsChanged(synchronized(groups) { groups.values.toList() })
            }
            "groupRemoved" -> {
                val id = event.getJSONObject("group").getString("id")
                synchronized(groups) { groups.remove(id) }
                transport.groupsChanged(synchronized(groups) { groups.values.toList() })
            }
        }
    }

    private fun replaceGroups(values: JSONArray) {
        synchronized(groups) {
            groups.clear()
            for (index in 0 until values.length()) {
                val group = values.getJSONObject(index).toTransportGroup()
                groups[group.id] = group
            }
        }
    }

    @Synchronized
    private fun request(type: String, values: JSONObject = JSONObject()): JSONObject {
        check(sessionId != 0L) { "Felrax transport session is not connected" }
        return requestRaw(
            JSONObject(values.toString())
                .put("requestId", "${transport.id}-${requestSequence.incrementAndGet()}")
                .put("sessionId", sessionId)
                .put("type", type),
            true,
        ).optJSONObject("result") ?: JSONObject()
    }

    private fun requestRaw(request: JSONObject, checkSession: Boolean): JSONObject {
        val response = JSONObject(
            FelraxNative.pluginRequest(
                busHandle,
                request.toString().toByteArray(Charsets.UTF_8),
            ).toString(Charsets.UTF_8),
        )
        if (!response.optBoolean("ok")) {
            val error = response.optJSONObject("error")
            throw IllegalStateException(
                "${error?.optString("code") ?: "transportRequestFailed"}: " +
                    (error?.optString("message") ?: "Felrax transport request failed"),
            )
        }
        if (checkSession && response.optLong("sessionId") != sessionId) {
            throw IllegalStateException("Felrax transport session changed unexpectedly")
        }
        return response
    }

    override fun close() {
        if (!active.compareAndSet(true, false)) return
        eventThread?.interrupt()
        eventThread = null
        if (sessionId != 0L) {
            runCatching { request("disconnect") }
            sessionId = 0L
        }
        sendExecutor.shutdownNow()
        runCatching(transport::close)
        FelraxNative.pluginDisconnected(pluginId)
    }

    private fun JSONObject.toTransportGroup(): FelraxTransportGroup = FelraxTransportGroup(
        id = getString("id"),
        name = getString("name"),
    )

    private companion object {
        const val TAG = "felrax-transport"
        const val HEARTBEAT_NANOS = 10_000_000_000L
        const val RECEIVE_BATCH_ENVELOPES = 256
        const val RECEIVE_BATCH_BYTES = 512 * 1024
    }
}

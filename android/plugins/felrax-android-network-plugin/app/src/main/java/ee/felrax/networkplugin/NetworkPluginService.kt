package com.felrax.networkplugin

import android.app.Service
import android.content.Intent
import android.content.ServiceConnection
import android.net.ConnectivityManager
import android.net.Network
import android.os.Binder
import android.os.IBinder
import android.util.Log
import android.util.Base64
import ee.felrax.networkplugin.GrpcClient
import ee.felrax.networkplugin.shortLogId
import ee.felrax.sdk.FelraxBusClient
import ee.felrax.sdk.FelraxPluginClient
import felrax_message.FelraxMessage
import com.google.protobuf.ByteString
import java.io.File
import java.io.FileOutputStream
import java.security.SecureRandom
import java.util.concurrent.ConcurrentLinkedDeque
import java.util.concurrent.Executors
import java.util.concurrent.ScheduledExecutorService
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean

class NetworkPluginService : Service() {

    private val TAG = "felrax-network"

    private lateinit var client: GrpcClient
    @Volatile
    private var busClient: FelraxBusClient? = null
    @Volatile
    private var pluginClient: FelraxPluginClient? = null
    @Volatile
    private var pluginToken: String? = null
    @Volatile
    private var pluginId: String = "network"
    private var busConn: ServiceConnection? = null
    private var networkCallback: ConnectivityManager.NetworkCallback? = null
    private val networkCallbackInitialized = AtomicBoolean(false)
    private val pendingCommands = ConcurrentLinkedDeque<FelraxMessage.Envelope>()
    private val secureRandom = SecureRandom()
    private val pendingHistory = ConcurrentLinkedDeque<FelraxMessage.Envelope>()
    private val pendingLive = ConcurrentLinkedDeque<FelraxMessage.Envelope>()
    private val historyReplayExecutor: ScheduledExecutorService =
        Executors.newSingleThreadScheduledExecutor()
    private val historyReplayScheduled = AtomicBoolean(false)
    private val pluginConnectScheduled = AtomicBoolean(false)
    private val destroyed = AtomicBoolean(false)
    private var busGeneration = 0L
    private var grpcGeneration = 0L
    private var fetchedBusGeneration = -1L
    private var fetchedGrpcGeneration = -1L
    private var replayedCacheBusGeneration = -1L
    private var historySyncToken = 0L
    private var historySyncInProgress = false
    private var replayCache: FelraxMessage.ReplayCache? = null
    //private val serverAddr = "192.168.3.11"
    private val serverAddr = "212.227.39.208"

    override fun onCreate() {
        super.onCreate()
        replayCache = loadReplayCache()

        client = GrpcClient(
            serverAddr,
            50051,
            listener = { envelope -> handleLiveEnvelope(envelope) },
            onStreamConnected = { generation ->
                synchronized(this) {
                    grpcGeneration = generation
                    maybeFetchHistory()
                }
            },
            onStreamDisconnected = { generation ->
                synchronized(this) {
                    if (grpcGeneration == generation && historySyncInProgress) {
                        Log.w(TAG, "gRPC stream disconnected during history sync")
                        abortHistorySync(historySyncToken, busGeneration, grpcGeneration)
                    }
                }
            }
        )

        client.start()
        registerNetworkReconnect()

        busConn = FelraxBusClient.connect(
            context = this,
            hostPackage = "ee.felrax.android",
            busHandle = 1L,
            onConnected = { newClient ->
                busClient?.close()
                busClient = newClient
                connectPluginApi()

                Log.i(TAG, "Connected to host bus")
                synchronized(this) {
                    busGeneration += 1
                }

                while (true) {
                    val env = pendingCommands.pollFirst() ?: break

                    try {
                        pluginClient?.sendNetworkEnvelope(env.toByteArray())
                            ?: throw IllegalStateException("Plugin API is not connected")
                    } catch (t: Throwable) {
                        Log.e(TAG, "Failed to send queued env", t)
                        pendingCommands.addFirst(env)
                        busClient = null
                        break
                    }
                }

                synchronized(this) {
                    maybeFetchHistory()
                }

            },
            onDisconnected = {
                Log.w(TAG, "Bus disconnected, nulling client")
                busClient = null
                pluginClient?.close()
                pluginClient = null
            },
            onError = { t ->
                Log.e(TAG, "connect error", t)
            }
        )
    }

    @Synchronized
    private fun connectPluginApi() {
        val bus = busClient ?: return
        val token = pluginToken ?: return
        pluginClient?.close()
        pluginClient = null
        val api = try {
            FelraxPluginClient.connect(
                bus = bus,
                pluginId = pluginId,
                capabilities = listOf("network.transport"),
                token = token
            )
        } catch (t: Throwable) {
            Log.e(TAG, "Plugin API connection failed; retrying", t)
            schedulePluginConnectRetry()
            return
        }
        api.addEventListener { event ->
            if (event.optString("type") != "networkEnvelope") return@addEventListener
            try {
                val bytes = Base64.decode(event.getString("dataBase64"), Base64.NO_WRAP)
                val envelope = FelraxMessage.Envelope.parseFrom(bytes)
                Log.d(TAG, "Core outbound message=${envelope.transportUid.shortLogId()}")
                client.sendEnvelope(envelope)
            } catch (t: Throwable) {
                Log.e(TAG, "Invalid outbound transport event", t)
            }
        }
        api.subscribe(network = true)
        pluginClient = api
        Log.i(TAG, "Network transport registered with Plugin API")
    }

    private fun schedulePluginConnectRetry() {
        if (destroyed.get() || !pluginConnectScheduled.compareAndSet(false, true)) return
        historyReplayExecutor.schedule(
            {
                pluginConnectScheduled.set(false)
                if (!destroyed.get()) connectPluginApi()
            },
            1,
            TimeUnit.SECONDS
        )
    }

    private fun forwardToHost(envelope: FelraxMessage.Envelope) {
        if (envelope.hasEncrypted() || envelope.hasReplayStatus()) {
            val api = pluginClient
            if (api != null) {
                try {
                    api.sendNetworkEnvelope(envelope.toByteArray())
                } catch (t: android.os.DeadObjectException) {
                    Log.w(TAG, "Dead binder; requeueing message=${envelope.transportUid.shortLogId()}")
                    busClient = null
                    if (!envelope.hasReplayStatus()) pendingCommands.addLast(envelope)
                } catch (t: Throwable) {
                    Log.e(TAG, "Host send failed; requeueing message=${envelope.transportUid.shortLogId()}", t)
                    if (!envelope.hasReplayStatus()) pendingCommands.addLast(envelope)
                }
            } else {
                if (envelope.hasReplayStatus()) {
                    Log.d(TAG, "Dropping ephemeral replay status while bus is disconnected")
                } else {
                    Log.w(TAG, "Host bus unavailable; queueing message=${envelope.transportUid.shortLogId()}")
                    pendingCommands.addLast(envelope)
                }
            }
        } else {
            Log.w(TAG, "Ignoring unsupported envelope")
        }
    }

    private fun registerNetworkReconnect() {
        val connectivity = getSystemService(ConnectivityManager::class.java)
        val callback = object : ConnectivityManager.NetworkCallback() {
            override fun onAvailable(network: Network) {
                if (networkCallbackInitialized.getAndSet(true)) {
                    client.reconnectNow("Android network changed or recovered")
                }
            }
        }
        try {
            connectivity.registerDefaultNetworkCallback(callback)
            networkCallback = callback
        } catch (t: Throwable) {
            Log.w(TAG, "Unable to monitor network changes; gRPC keepalive remains active", t)
        }
    }

    private fun sendReplayStatus(active: Boolean) {
        forwardToHost(replayStatusEnvelope(active))
    }

    private fun replayStatusEnvelope(active: Boolean): FelraxMessage.Envelope =
        FelraxMessage.Envelope.newBuilder()
            .setVersion(FelraxMessage.Version.VERSION_1)
            .setTransportUid(
                ByteString.copyFrom(ByteArray(16).also(secureRandom::nextBytes))
            )
            .setGroupId(ByteString.copyFrom(ByteArray(16)))
            .setReplayStatus(
                FelraxMessage.ReplayStatus.newBuilder()
                    .setActive(active)
                    .build()
            )
            .build()

    private fun maybeFetchHistory() {
        if (busClient == null || grpcGeneration == 0L) return
        if (
            fetchedBusGeneration == busGeneration &&
            fetchedGrpcGeneration == grpcGeneration
        ) return

        pendingHistory.clear()
        historySyncInProgress = true
        sendReplayStatus(true)
        if (replayedCacheBusGeneration != busGeneration) {
            replayCache?.let { enqueueHistorical(orderedReplay(it.snapshotList)) }
            replayedCacheBusGeneration = busGeneration
        }
        fetchedBusGeneration = busGeneration
        fetchedGrpcGeneration = grpcGeneration
        val fetchBusGeneration = busGeneration
        val fetchGrpcGeneration = grpcGeneration
        val syncToken = ++historySyncToken
        Log.i(
            TAG,
            "Connections ready; syncing paged history " +
                "(bus=$busGeneration, grpc=$grpcGeneration)"
        )
        val cached = replayCache
        if (cached == null) {
            syncFull(
                firstPage = null,
                beforeCursor = 0L,
                seen = hashSetOf(),
                snapshot = linkedMapOf(),
                syncToken = syncToken,
                fetchBusGeneration = fetchBusGeneration,
                fetchGrpcGeneration = fetchGrpcGeneration
            )
            return
        }
        client.fetchPage(
            afterCursor = cached.cursor,
            beforeCursor = 0L,
            limit = FETCH_PAGE_SIZE,
            newestFirst = false,
            onPage = { firstPage ->
                if (!historySyncCurrent(syncToken, fetchBusGeneration, fetchGrpcGeneration)) {
                    return@fetchPage
                }
                if (firstPage.storeId == cached.storeId) {
                    val snapshot = snapshotMap(cached.snapshotList)
                    syncDelta(
                        firstPage,
                        snapshot,
                        linkedMapOf(),
                        syncToken,
                        fetchBusGeneration,
                        fetchGrpcGeneration,
                        firstPage.highWatermark
                    )
                } else {
                    Log.i(TAG, "Server store changed; rebuilding replay cache")
                    syncFull(
                        firstPage = null,
                        beforeCursor = 0L,
                        seen = hashSetOf(),
                        snapshot = linkedMapOf(),
                        syncToken = syncToken,
                        fetchBusGeneration = fetchBusGeneration,
                        fetchGrpcGeneration = fetchGrpcGeneration
                    )
                }
            },
            onError = { t ->
                Log.e(TAG, "History sync failed", t)
                abortHistorySync(syncToken, fetchBusGeneration, fetchGrpcGeneration)
            }
        )
    }

    private fun syncDelta(
        page: FelraxMessage.FetchPage,
        snapshot: MutableMap<ByteString, FelraxMessage.Envelope>,
        changes: MutableMap<ByteString, FelraxMessage.Envelope>,
        syncToken: Long,
        fetchBusGeneration: Long,
        fetchGrpcGeneration: Long,
        targetHighWatermark: Long
    ) {
        if (!historySyncCurrent(syncToken, fetchBusGeneration, fetchGrpcGeneration)) return
        applyForwardPage(page, snapshot, changes)
        if (page.hasMore) {
            val after = page.itemsList.lastOrNull()?.cursor
            if (after == null) {
                Log.e(TAG, "Delta history page claimed more data but contained no cursor")
                abortHistorySync(syncToken, fetchBusGeneration, fetchGrpcGeneration)
                return
            }
            client.fetchPage(
                afterCursor = after,
                beforeCursor = targetHighWatermark + 1L,
                limit = FETCH_PAGE_SIZE,
                newestFirst = false,
                onPage = {
                    syncDelta(
                        it,
                        snapshot,
                        changes,
                        syncToken,
                        fetchBusGeneration,
                        fetchGrpcGeneration,
                        targetHighWatermark
                    )
                },
                onError = {
                    Log.e(TAG, "Delta history page failed", it)
                    abortHistorySync(syncToken, fetchBusGeneration, fetchGrpcGeneration)
                }
            )
            return
        }
        finishHistorySync(page.storeId, targetHighWatermark, snapshot, changes.values)
    }

    private fun syncFull(
        firstPage: FelraxMessage.FetchPage?,
        beforeCursor: Long,
        seen: MutableSet<ByteString>,
        snapshot: MutableMap<ByteString, FelraxMessage.Envelope>,
        syncToken: Long,
        fetchBusGeneration: Long,
        fetchGrpcGeneration: Long,
        storeId: String = "",
        targetHighWatermark: Long = 0L
    ) {
        val consume: (FelraxMessage.FetchPage) -> Unit = consume@{ page ->
            if (historySyncCurrent(syncToken, fetchBusGeneration, fetchGrpcGeneration)) {
                val stableStoreId = if (storeId.isEmpty()) page.storeId else storeId
                val stableHighWatermark =
                    if (targetHighWatermark == 0L) page.highWatermark else targetHighWatermark
                page.itemsList.forEach { item ->
                    if (item.hasEnvelope()) {
                        val envelope = item.envelope
                        if (envelope.hasEncrypted()) {
                            val payload = envelope.encrypted
                            val key = payload.snapshotKey
                            if (!key.isEmpty && seen.add(key) &&
                                payload.snapshotVisible && !expired(payload.expiresAt)
                            ) {
                                snapshot[key] = envelope
                            }
                        }
                    }
                }
                if (page.hasMore) {
                    val nextCursor = page.itemsList.lastOrNull()?.cursor
                    if (nextCursor == null) {
                        Log.e(TAG, "Full history page claimed more data but contained no cursor")
                        abortHistorySync(
                            syncToken,
                            fetchBusGeneration,
                            fetchGrpcGeneration
                        )
                        return@consume
                    }
                    syncFull(
                        firstPage = null,
                        beforeCursor = nextCursor,
                        seen = seen,
                        snapshot = snapshot,
                        syncToken = syncToken,
                        fetchBusGeneration = fetchBusGeneration,
                        fetchGrpcGeneration = fetchGrpcGeneration,
                        storeId = stableStoreId,
                        targetHighWatermark = stableHighWatermark
                    )
                } else {
                    finishHistorySync(
                        stableStoreId,
                        stableHighWatermark,
                        snapshot,
                        snapshot.values
                    )
                }
            }
        }
        if (firstPage != null) {
            consume(firstPage)
        } else {
            client.fetchPage(
                afterCursor = 0L,
                beforeCursor = beforeCursor,
                limit = FETCH_PAGE_SIZE,
                newestFirst = true,
                onPage = consume,
                onError = {
                    Log.e(TAG, "Full history page failed", it)
                    abortHistorySync(syncToken, fetchBusGeneration, fetchGrpcGeneration)
                }
            )
        }
    }

    private fun finishHistorySync(
        storeId: String,
        highWatermark: Long,
        snapshot: MutableMap<ByteString, FelraxMessage.Envelope>,
        replay: Collection<FelraxMessage.Envelope>
    ) {
        val cache = FelraxMessage.ReplayCache.newBuilder()
            .setStoreId(storeId)
            .setCursor(highWatermark)
            .addAllSnapshot(snapshot.values)
            .build()
        replayCache = cache
        saveReplayCache(cache)
        enqueueHistorical(orderedReplay(replay))
        finishBufferedLive()
        enqueueHistorical(replayStatusEnvelope(false))
        Log.i(
            TAG,
            "History sync complete: current=${snapshot.size}, replaying=${replay.size}"
        )
    }

    private fun handleLiveEnvelope(envelope: FelraxMessage.Envelope) {
        val buffer = synchronized(this) {
            if (historySyncInProgress) {
                pendingLive.addLast(envelope)
                true
            } else {
                false
            }
        }
        if (!buffer) forwardToHost(envelope)
    }

    private fun finishBufferedLive() {
        val buffered = synchronized(this) {
            historySyncInProgress = false
            buildList {
                while (true) add(pendingLive.pollFirst() ?: break)
            }
        }
        enqueueHistorical(buffered)
    }

    private fun abortHistorySync(
        token: Long,
        expectedBusGeneration: Long,
        expectedGrpcGeneration: Long
    ) {
        if (historySyncCurrent(token, expectedBusGeneration, expectedGrpcGeneration)) {
            finishBufferedLive()
            sendReplayStatus(false)
        }
    }

    private fun applyForwardPage(
        page: FelraxMessage.FetchPage,
        snapshot: MutableMap<ByteString, FelraxMessage.Envelope>,
        changes: MutableMap<ByteString, FelraxMessage.Envelope>
    ) {
        page.itemsList.forEach { item ->
            if (!item.hasEnvelope()) return@forEach
            val envelope = item.envelope
            if (!envelope.hasEncrypted()) return@forEach
            val payload = envelope.encrypted
            val key = payload.snapshotKey
            if (key.isEmpty) return@forEach
            changes[key] = envelope
            if (payload.snapshotVisible && !expired(payload.expiresAt)) {
                snapshot[key] = envelope
            } else {
                snapshot.remove(key)
            }
        }
    }

    private fun snapshotMap(
        envelopes: List<FelraxMessage.Envelope>
    ): MutableMap<ByteString, FelraxMessage.Envelope> {
        val map = linkedMapOf<ByteString, FelraxMessage.Envelope>()
        envelopes.forEach { envelope ->
            if (envelope.hasEncrypted() && !envelope.encrypted.snapshotKey.isEmpty) {
                map[envelope.encrypted.snapshotKey] = envelope
            }
        }
        return map
    }

    private fun orderedReplay(
        envelopes: Collection<FelraxMessage.Envelope>
    ): List<FelraxMessage.Envelope> {
        val plis = ArrayDeque<FelraxMessage.Envelope>()
        val objects = ArrayDeque<FelraxMessage.Envelope>()
        envelopes.forEach { envelope ->
            if (envelope.hasEncrypted() && envelope.encrypted.expiresAt != 0L) {
                plis.addLast(envelope)
            } else {
                objects.addLast(envelope)
            }
        }
        val ordered = ArrayList<FelraxMessage.Envelope>(envelopes.size)
        while (plis.isNotEmpty() || objects.isNotEmpty()) {
            repeat(REPLAY_PAGE_SIZE) {
                plis.removeFirstOrNull()?.let(ordered::add)
            }
            repeat(REPLAY_PAGE_SIZE) {
                objects.removeFirstOrNull()?.let(ordered::add)
            }
        }
        return ordered
    }

    private fun historySyncCurrent(
        token: Long,
        expectedBusGeneration: Long,
        expectedGrpcGeneration: Long
    ): Boolean = synchronized(this) {
        historySyncInProgress &&
            token == historySyncToken &&
            busGeneration == expectedBusGeneration &&
            grpcGeneration == expectedGrpcGeneration
    }

    private fun expired(expiresAt: Long): Boolean =
        expiresAt != 0L && System.currentTimeMillis() / 1000L > expiresAt

    private fun loadReplayCache(): FelraxMessage.ReplayCache? =
        try {
            val file = File(filesDir, REPLAY_CACHE_FILE)
            if (file.exists()) FelraxMessage.ReplayCache.parseFrom(file.readBytes()) else null
        } catch (t: Throwable) {
            Log.w(TAG, "Unable to load replay cache", t)
            null
        }

    private fun saveReplayCache(cache: FelraxMessage.ReplayCache) {
        try {
            val target = File(filesDir, REPLAY_CACHE_FILE)
            val temporary = File(filesDir, "$REPLAY_CACHE_FILE.tmp")
            FileOutputStream(temporary).use { cache.writeTo(it) }
            if (target.exists()) target.delete()
            if (!temporary.renameTo(target)) {
                throw IllegalStateException("Unable to install replay cache")
            }
        } catch (t: Throwable) {
            Log.w(TAG, "Unable to save replay cache", t)
        }
    }

    private fun enqueueHistorical(envelope: FelraxMessage.Envelope) {
        pendingHistory.addLast(envelope)
        if (historyReplayScheduled.compareAndSet(false, true)) {
            historyReplayExecutor.execute { replayNextHistorical() }
        }
    }

    private fun enqueueHistorical(envelopes: List<FelraxMessage.Envelope>) {
        envelopes.forEach(pendingHistory::addLast)
        if (historyReplayScheduled.compareAndSet(false, true)) {
            historyReplayExecutor.execute { replayNextHistorical() }
        }
    }

    private fun replayNextHistorical() {
        repeat(REPLAY_PAGE_SIZE) {
            val envelope = pendingHistory.pollFirst() ?: return@repeat
            forwardToHost(envelope)
        }

        if (pendingHistory.isNotEmpty()) {
            historyReplayExecutor.schedule(
                { replayNextHistorical() },
                HISTORY_REPLAY_DELAY_MS,
                TimeUnit.MILLISECONDS
            )
            return
        }

        historyReplayScheduled.set(false)
        if (pendingHistory.isNotEmpty() && historyReplayScheduled.compareAndSet(false, true)) {
            historyReplayExecutor.execute { replayNextHistorical() }
        }
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        return START_STICKY
    }

    override fun onDestroy() {
        destroyed.set(true)
        networkCallback?.let { callback ->
            try {
                getSystemService(ConnectivityManager::class.java)
                    .unregisterNetworkCallback(callback)
            } catch (_: Throwable) {
            }
        }
        networkCallback = null

        try {
            busConn?.let { unbindService(it) }
        } catch (_: Throwable) {
        }

        busConn = null
        busClient = null
        pluginClient?.close()
        pluginClient = null
        pendingHistory.clear()
        pendingLive.clear()
        historyReplayExecutor.shutdownNow()

        client.stop()

        super.onDestroy()
    }

    override fun onBind(intent: Intent?): IBinder {
        pluginId = intent?.getStringExtra("felrax.plugin.id") ?: "network"
        pluginToken = intent?.getStringExtra("felrax.plugin.token")
        connectPluginApi()
        Log.d(TAG, "Plugin bound")
        return Binder()
    }

    private companion object {
        const val FETCH_PAGE_SIZE = 1_000
        const val REPLAY_PAGE_SIZE = 100
        const val HISTORY_REPLAY_DELAY_MS = 1L
        const val REPLAY_CACHE_FILE = "map-replay.pb"
    }

}

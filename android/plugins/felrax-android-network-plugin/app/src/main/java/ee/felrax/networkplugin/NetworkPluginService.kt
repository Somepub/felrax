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
import ee.felrax.networkplugin.compactLog
import ee.felrax.sdk.FelraxBusClient
import ee.felrax.sdk.FelraxPluginClient
import felrax_discovery.FelraxDiscovery
import felrax_message.FelraxMessage
import com.google.protobuf.ByteString
import java.io.File
import java.io.FileOutputStream
import java.security.SecureRandom
import java.util.concurrent.Executors
import java.util.concurrent.ScheduledExecutorService
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean

class NetworkPluginService : Service() {

    private val TAG = "felrax-plugin-network"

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
    private var discoveryPublisher: DiscoveryPublisher? = null
    private val networkCallbackInitialized = AtomicBoolean(false)
    private val pendingCommands = BoundedEnvelopeQueue(
        MAX_PENDING_COMMANDS,
        MAX_PENDING_COMMAND_BYTES
    )
    private val secureRandom = SecureRandom()
    private val pendingHistory = BoundedEnvelopeQueue(
        MAX_PENDING_HISTORY,
        MAX_PENDING_HISTORY_BYTES
    )
    private val pendingLive = BoundedEnvelopeQueue(
        MAX_PENDING_LIVE,
        MAX_PENDING_LIVE_BYTES
    )
    private val historyReplayExecutor: ScheduledExecutorService =
        Executors.newSingleThreadScheduledExecutor()
    private val pluginMaintenanceExecutor: ScheduledExecutorService =
        Executors.newSingleThreadScheduledExecutor()
    private val historyReplayScheduled = AtomicBoolean(false)
    private val pluginConnectScheduled = AtomicBoolean(false)
    private val destroyed = AtomicBoolean(false)
    private var busGeneration = 0L
    private var grpcGeneration = 0L
    private var fetchedBusGeneration = -1L
    private var fetchedGrpcGeneration = -1L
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
        discoveryPublisher = DiscoveryPublisher { pluginClient }.also { it.start() }
        pluginMaintenanceExecutor.scheduleAtFixedRate(
            { maintainPluginHeartbeat() },
            PLUGIN_HEARTBEAT_SECONDS,
            PLUGIN_HEARTBEAT_SECONDS,
            TimeUnit.SECONDS
        )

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
                        queuePendingCommand(env, atFront = true)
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
                capabilities = listOf(
                    "network.transport",
                    "discovery.nearby",
                    "groups.presence",
                    "groups.read"
                ),
                token = token
            )
        } catch (t: Throwable) {
            Log.e(TAG, "Plugin API connection failed; retrying", t)
            schedulePluginConnectRetry()
            return
        }
        api.addEventListener { event ->
            when (event.optString("type")) {
                "networkEnvelope" -> {
                    try {
                        val bytes = Base64.decode(event.getString("dataBase64"), Base64.NO_WRAP)
                        val envelope = FelraxMessage.Envelope.parseFrom(bytes)
                        Log.d(TAG, "APP→PLUGIN ${envelope.compactLog()}")
                        client.sendEnvelope(envelope)
                    } catch (t: Throwable) {
                        Log.e(TAG, "Invalid outbound transport event", t)
                    }
                }

            }
        }
        api.subscribe(network = true, presence = true, discovery = true)
        pluginClient = api
        discoveryPublisher?.publishNow()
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

    private fun maintainPluginHeartbeat() {
        if (destroyed.get()) return
        val api = pluginClient ?: run {
            connectPluginApi()
            return
        }
        try {
            api.heartbeat()
        } catch (t: Throwable) {
            Log.w(TAG, "Plugin API heartbeat failed; reconnecting", t)
            pluginClient?.close()
            pluginClient = null
            connectPluginApi()
        }
    }

    private fun forwardToHost(envelope: FelraxMessage.Envelope) {
        if (envelope.hasMls() || envelope.hasReplayStatus() || envelope.hasAck() || envelope.hasDiscovery()) {
            val api = pluginClient
            if (api != null) {
                try {
                    Log.d(TAG, "PLUGIN→APP ${envelope.compactLog()}")
                    api.sendNetworkEnvelope(envelope.toByteArray())
                } catch (t: android.os.DeadObjectException) {
                    Log.w(TAG, "Dead binder; requeueing message=${envelope.transportUid.shortLogId()}")
                    busClient = null
                    if (!envelope.hasReplayStatus()) queuePendingCommand(envelope)
                } catch (t: Throwable) {
                    Log.e(TAG, "Host send failed; requeueing message=${envelope.transportUid.shortLogId()}", t)
                    if (!envelope.hasReplayStatus()) queuePendingCommand(envelope)
                }
            } else {
                if (envelope.hasReplayStatus()) {
                    Log.d(TAG, "Dropping ephemeral replay status while bus is disconnected")
                } else {
                    Log.w(TAG, "Host bus unavailable; queueing message=${envelope.transportUid.shortLogId()}")
                    queuePendingCommand(envelope)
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
                afterCursor = 0L,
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
                    syncDelta(
                        firstPage,
                        syncToken,
                        fetchBusGeneration,
                        fetchGrpcGeneration,
                        firstPage.highWatermark
                    )
                } else {
                    Log.i(TAG, "Server store changed; rebuilding replay cache")
                    syncFull(
                        firstPage = null,
                        afterCursor = 0L,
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
        syncToken: Long,
        fetchBusGeneration: Long,
        fetchGrpcGeneration: Long,
        targetHighWatermark: Long
    ) {
        if (!historySyncCurrent(syncToken, fetchBusGeneration, fetchGrpcGeneration)) return
        enqueueMlsPage(page)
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
        finishHistorySync(page.storeId, targetHighWatermark)
    }

    private fun syncFull(
        firstPage: FelraxMessage.FetchPage?,
        afterCursor: Long,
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
                enqueueMlsPage(page)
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
                        afterCursor = nextCursor,
                        syncToken = syncToken,
                        fetchBusGeneration = fetchBusGeneration,
                        fetchGrpcGeneration = fetchGrpcGeneration,
                        storeId = stableStoreId,
                        targetHighWatermark = stableHighWatermark
                    )
                } else {
                    finishHistorySync(
                        stableStoreId,
                        stableHighWatermark
                    )
                }
            }
        }
        if (firstPage != null) {
            consume(firstPage)
        } else {
            client.fetchPage(
                afterCursor = afterCursor,
                beforeCursor = targetHighWatermark.takeIf { it != 0L }?.plus(1L) ?: 0L,
                limit = FETCH_PAGE_SIZE,
                newestFirst = false,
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
        highWatermark: Long
    ) {
        val cache = FelraxMessage.ReplayCache.newBuilder()
            .setStoreId(storeId)
            .setCursor(highWatermark)
            .build()
        replayCache = cache
        saveReplayCache(cache)
        finishBufferedLive()
        enqueueHistorical(replayStatusEnvelope(false))
        Log.i(
            TAG,
            "History sync complete: cursor=$highWatermark"
        )
    }

    private fun handleLiveEnvelope(envelope: FelraxMessage.Envelope) {
        if (envelope.hasDiscovery()) {
            try {
                val packet = FelraxDiscovery.DiscoveryPacket.parseFrom(
                    envelope.discovery.packet
                )
                if (packet.bodyCase == FelraxDiscovery.DiscoveryPacket.BodyCase.ANNOUNCEMENT) {
                    discoveryPublisher?.observeAnnouncement(
                        packet.announcement.discoveryId
                    )
                }
            } catch (t: Throwable) {
                Log.w(TAG, "Unable to inspect live discovery envelope", t)
            }
            forwardToHost(envelope)
            return
        }
        val buffer = synchronized(this) {
            if (historySyncInProgress) {
                val result = pendingLive.addLast(envelope)
                logQueuePressure("live sync", result)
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
            pendingLive.drain()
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

    private fun enqueueMlsPage(page: FelraxMessage.FetchPage) {
        page.itemsList.forEach { item ->
            if (item.hasEnvelope() && item.envelope.hasMls()) {
                enqueueHistorical(item.envelope)
            }
        }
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

    private fun loadReplayCache(): FelraxMessage.ReplayCache? =
        try {
            val file = File(filesDir, REPLAY_CACHE_FILE)
            if (!file.exists()) {
                null
            } else if (file.length() > MAX_REPLAY_CACHE_BYTES) {
                Log.w(TAG, "Ignoring oversized legacy replay cache (${file.length()} bytes)")
                null
            } else {
                file.inputStream().use(FelraxMessage.ReplayCache::parseFrom)
            }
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
        val result = pendingHistory.addLast(envelope)
        logQueuePressure("history replay", result)
        if (!result.accepted) return
        if (historyReplayScheduled.compareAndSet(false, true)) {
            historyReplayExecutor.execute { replayNextHistorical() }
        }
    }

    private fun enqueueHistorical(envelopes: List<FelraxMessage.Envelope>) {
        envelopes.forEach { envelope ->
            logQueuePressure("history replay", pendingHistory.addLast(envelope))
        }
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

    private fun queuePendingCommand(
        envelope: FelraxMessage.Envelope,
        atFront: Boolean = false
    ) {
        val result = if (atFront) {
            pendingCommands.addFirst(envelope)
        } else {
            pendingCommands.addLast(envelope)
        }
        logQueuePressure("host command", result)
    }

    private fun logQueuePressure(
        queue: String,
        result: BoundedEnvelopeQueue.AddResult
    ) {
        when {
            !result.accepted -> Log.e(TAG, "Dropping envelope larger than the $queue queue limit")
            result.dropped > 0 -> Log.w(
                TAG,
                "$queue queue reached its memory limit; dropped ${result.dropped} oldest envelope(s)"
            )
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
        discoveryPublisher?.close()
        discoveryPublisher = null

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
        pluginMaintenanceExecutor.shutdownNow()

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
        const val PLUGIN_HEARTBEAT_SECONDS = 5L
        const val REPLAY_CACHE_FILE = "map-replay.pb"
        const val MAX_REPLAY_CACHE_BYTES = 1L * 1024 * 1024
        const val MAX_PENDING_COMMANDS = 2_048
        const val MAX_PENDING_COMMAND_BYTES = 8L * 1024 * 1024
        const val MAX_PENDING_HISTORY = 8_192
        const val MAX_PENDING_HISTORY_BYTES = 24L * 1024 * 1024
        const val MAX_PENDING_LIVE = 4_096
        const val MAX_PENDING_LIVE_BYTES = 12L * 1024 * 1024
    }

}

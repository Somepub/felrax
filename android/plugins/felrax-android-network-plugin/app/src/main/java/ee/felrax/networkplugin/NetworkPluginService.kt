package com.felrax.networkplugin

import android.app.Service
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.content.Intent
import android.os.Binder
import android.os.Build
import android.os.IBinder
import android.util.Base64
import android.util.Log
import ee.felrax.networkplugin.GrpcClient
import ee.felrax.networkplugin.NetworkIngressSource
import ee.felrax.networkplugin.compactLog
import ee.felrax.networkplugin.shortLogId
import ee.felrax.sdk.FelraxBusClient
import ee.felrax.sdk.FelraxBusConnection
import ee.felrax.sdk.FelraxPluginClient
import felrax_message.FelraxMessage
import java.io.File
import java.util.concurrent.Executors
import java.util.concurrent.ScheduledExecutorService
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicInteger

class NetworkPluginService : Service() {
    private lateinit var client: GrpcClient
    @Volatile private var busClient: FelraxBusClient? = null
    @Volatile private var pluginClient: FelraxPluginClient? = null
    @Volatile private var pluginToken: String? = null
    @Volatile private var pluginId = "network"
    private var busConnection: FelraxBusConnection? = null
    private val pendingHost = BoundedEnvelopeQueue(MAX_PENDING_HOST, MAX_PENDING_HOST_BYTES)
    private val maintenance: ScheduledExecutorService = Executors.newSingleThreadScheduledExecutor()
    private val reconnectScheduled = AtomicBoolean(false)
    private val reconnectAttempt = AtomicInteger(0)
    private val destroyed = AtomicBoolean(false)
    private val connectionGeneration = java.util.concurrent.atomic.AtomicLong(0L)

    override fun onCreate() {
        super.onCreate()
        val networkSettings = getSharedPreferences("felrax.runtime", MODE_PRIVATE)
        val legacyHost = networkSettings.getString("network.host", SERVER_HOST) ?: SERVER_HOST
        val legacyPort = networkSettings.getInt("network.port", SERVER_PORT)
        val endpoint = networkSettings.getString("network.endpoint", null) ?: "$legacyHost:$legacyPort"
        val accessToken = networkSettings.getString("network.accessToken", "").orEmpty()
        Log.i(TAG, "Native network transport starting protocol=gRPC endpoint=$endpoint")
        client = GrpcClient(
            endpoint = endpoint,
            accessToken = accessToken,
            cachePath = File(filesDir, REPLAY_CACHE_FILE).absolutePath,
            listener = ::handleInbound,
            onStreamConnected = { generation ->
                Log.i(TAG, "gRPC stream connected generation=$generation")
                client.setHostAvailable(pluginClient != null)
            },
            onStreamDisconnected = { generation ->
                Log.w(TAG, "gRPC stream disconnected generation=$generation")
            }
        )
        client.start()
        maintenance.scheduleAtFixedRate(
            ::maintainPluginConnection,
            HEARTBEAT_SECONDS,
            HEARTBEAT_SECONDS,
            TimeUnit.SECONDS
        )
    }

    @Synchronized
    private fun connectHostBus(hostPackage: String) {
        busConnection?.close()
        busConnection = FelraxBusClient.connect(
            context = this,
            hostPackage = hostPackage,
            busHandle = 1L,
            onConnected = { bus ->
                busClient?.close()
                busClient = bus
                connectPluginApi()
                flushPendingHost()
                Log.i(TAG, "Connected to host bus")
            },
            onDisconnected = {
                Log.w(TAG, "Host bus disconnected")
                busClient = null
                pluginClient?.close()
                pluginClient = null
                client.setHostAvailable(false)
            },
            onError = { error -> Log.e(TAG, "Host bus connection failed", error) }
        )
    }

    @Synchronized
    private fun connectPluginApi() {
        if (destroyed.get()) return
        val bus = busClient ?: return
        val token = pluginToken ?: return
        val generation = connectionGeneration.incrementAndGet()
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
        } catch (error: Throwable) {
            Log.e(TAG, "Plugin API connection failed", error)
            client.setHostAvailable(false)
            scheduleReconnect()
            return
        }
        try {
            api.addEventListener { event ->
                if (connectionGeneration.get() != generation) return@addEventListener
                if (event.optString("type") != "networkEnvelope") return@addEventListener
                try {
                    val envelope = FelraxMessage.Envelope.parseFrom(
                        Base64.decode(event.getString("dataBase64"), Base64.NO_WRAP)
                    )
                    Log.d(TAG, "APP→PLUGIN ${envelope.compactLog()}")
                    client.sendEnvelope(envelope)
                } catch (error: Throwable) {
                    Log.e(TAG, "Invalid outbound network event", error)
                }
            }
            api.subscribe(
                network = true,
                presence = true,
                discovery = true,
                includeSnapshot = false,
            )
        } catch (error: Throwable) {
            api.close()
            Log.e(TAG, "Plugin API subscription failed", error)
            client.setHostAvailable(false)
            scheduleReconnect()
            return
        }
        pluginClient = api
        reconnectAttempt.set(0)
        client.setHostAvailable(true)
        flushPendingHost()
        Log.i(TAG, "Network transport registered with Plugin API")
    }

    private fun handleInbound(
        envelope: FelraxMessage.Envelope,
        source: NetworkIngressSource
    ) {
        forwardToHost(envelope, source)
    }

    private fun forwardToHost(
        envelope: FelraxMessage.Envelope,
        source: NetworkIngressSource
    ) {
        if (!(envelope.hasMls()
                    || envelope.hasStaticGroup()
                    || envelope.hasTransport()
                    || envelope.hasReplayStatus()
                    || envelope.hasDiscovery())) return
        val api = pluginClient
        if (api == null) {
            if (!envelope.hasReplayStatus()) queuePendingHost(envelope, source)
            return
        }
        try {
            Log.d(TAG, "PLUGIN→APP ${envelope.compactLog()}")
            api.sendNetworkEnvelope(envelope.toByteArray(), source.wireName)
        } catch (error: Throwable) {
            Log.w(TAG, "Host delivery failed message=${envelope.transportUid.shortLogId()}", error)
            if (!envelope.hasReplayStatus()) queuePendingHost(envelope, source)
        }
    }

    private fun queuePendingHost(
        envelope: FelraxMessage.Envelope,
        source: NetworkIngressSource
    ) {
        val result = pendingHost.addLast(envelope, source)
        when {
            !result.accepted -> Log.e(TAG, "Dropping oversized host-bound envelope")
            result.dropped > 0 -> Log.w(TAG, "Host queue dropped ${result.dropped} old envelope(s)")
        }
    }

    private fun flushPendingHost() {
        while (true) {
            val entry = pendingHost.pollFirst() ?: return
            val api = pluginClient ?: run {
                queuePendingHost(entry.envelope, entry.source)
                return
            }
            try {
                api.sendNetworkEnvelope(entry.envelope.toByteArray(), entry.source.wireName)
            } catch (error: Throwable) {
                queuePendingHost(entry.envelope, entry.source)
                Log.w(TAG, "Unable to flush host queue", error)
                return
            }
        }
    }

    private fun maintainPluginConnection() {
        if (destroyed.get()) return
        val api = pluginClient
        if (api == null) {
            connectPluginApi()
            return
        }
        try {
            api.heartbeat()
        } catch (error: Throwable) {
            Log.w(TAG, "Plugin API heartbeat failed", error)
            pluginClient?.close()
            pluginClient = null
            client.setHostAvailable(false)
            connectPluginApi()
        }
    }

    private fun scheduleReconnect() {
        if (!reconnectScheduled.compareAndSet(false, true)) return
        val attempt = reconnectAttempt.getAndIncrement().coerceAtMost(5)
        val delay = (1L shl attempt).coerceAtMost(30L)
        maintenance.schedule({
            reconnectScheduled.set(false)
            connectPluginApi()
        }, delay, TimeUnit.SECONDS)
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int = START_STICKY

    override fun onBind(intent: Intent?): IBinder {
        if (intent?.getBooleanExtra("felrax.plugin.foreground", true) != false) {
            startNetworkForegroundService()
        }
        pluginId = intent?.getStringExtra("felrax.plugin.id") ?: "network"
        pluginToken = intent?.getStringExtra("felrax.plugin.token")
        val hostPackage = intent?.getStringExtra("felrax.host.package")
            ?: "ee.felrax.android"
        connectHostBus(hostPackage)
        return Binder()
    }

    override fun onDestroy() {
        destroyed.set(true)
        client.setHostAvailable(false)
        client.stop()
        busConnection?.close()
        pluginClient?.close()
        pendingHost.clear()
        maintenance.shutdownNow()
        stopForeground(STOP_FOREGROUND_REMOVE)
        super.onDestroy()
    }

    private fun startNetworkForegroundService() {
        val manager = getSystemService(NotificationManager::class.java)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            manager.createNotificationChannel(
                NotificationChannel(
                    NOTIFICATION_CHANNEL,
                    "Felrax network",
                    NotificationManager.IMPORTANCE_LOW,
                ).apply {
                    description = "Keeps the Felrax network transport connected"
                    setShowBadge(false)
                },
            )
        }
        val notification = Notification.Builder(this, NOTIFICATION_CHANNEL)
            .setSmallIcon(android.R.drawable.ic_menu_upload)
            .setContentTitle("Felrax network")
            .setContentText("Network transport is running")
            .setCategory(Notification.CATEGORY_SERVICE)
            .setOngoing(true)
            .setShowWhen(false)
            .build()
        startForeground(NOTIFICATION_ID, notification)
    }

    private companion object {
        const val TAG = "felrax-plugin-network"
        const val SERVER_HOST = "127.0.0.1"
        const val SERVER_PORT = 50051
        const val HEARTBEAT_SECONDS = 5L
        const val REPLAY_CACHE_FILE = "map-replay.pb"
        const val NOTIFICATION_CHANNEL = "felrax-network"
        const val NOTIFICATION_ID = 0x464E
        const val MAX_PENDING_HOST = 4_096
        const val MAX_PENDING_HOST_BYTES = 16L * 1024 * 1024
    }
}

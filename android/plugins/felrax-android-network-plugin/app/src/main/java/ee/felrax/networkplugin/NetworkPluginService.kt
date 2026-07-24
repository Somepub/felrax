package com.felrax.networkplugin

import android.app.Service
import android.content.Intent
import android.content.ServiceConnection
import android.os.Binder
import android.os.IBinder
import android.util.Log
import ee.felrax.networkplugin.GrpcClient
import ee.felrax.sdk.FelraxBusClient
import felrax_message.FelraxMessage
import java.util.UUID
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
    private var busConn: ServiceConnection? = null
    private val pendingCommands = ConcurrentLinkedDeque<FelraxMessage.Envelope>()
    private val pendingHistory = ConcurrentLinkedDeque<FelraxMessage.Envelope>()
    private val historyReplayExecutor: ScheduledExecutorService =
        Executors.newSingleThreadScheduledExecutor()
    private val historyReplayScheduled = AtomicBoolean(false)
    private var busGeneration = 0L
    private var grpcGeneration = 0L
    private var fetchedBusGeneration = -1L
    private var fetchedGrpcGeneration = -1L
    //private val serverAddr = "192.168.3.11"
    private val serverAddr = "212.227.39.208"

    override fun onCreate() {
        super.onCreate()

        client = GrpcClient(
            serverAddr,
            50051,
            listener = { envelope -> forwardToHost(envelope) },
            onStreamConnected = { generation ->
                synchronized(this) {
                    grpcGeneration = generation
                    maybeFetchHistory()
                }
            }
        )

        client.start()

        busConn = FelraxBusClient.connect(
            context = this,
            hostPackage = "ee.felrax.android",
            busHandle = 1L,
            onConnected = { newClient ->
                busClient?.close()
                busClient = newClient

                Log.i(TAG, "Connected to host bus")
                synchronized(this) {
                    busGeneration += 1
                }

                while (true) {
                    val env = pendingCommands.pollFirst() ?: break

                    try {
                        newClient.send(env)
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

                newClient.addEventListener { envelope ->
                    Log.d(TAG, "Sending bus env to grpc: ${envelope.uid}")
                    client.sendEnvelope(envelope)
                }
            },
            onDisconnected = {
                Log.w(TAG, "Bus disconnected, nulling client")
                busClient = null
            },
            onError = { t ->
                Log.e(TAG, "connect error", t)
            }
        )
    }

    private fun forwardToHost(envelope: FelraxMessage.Envelope) {
        Log.i(TAG, "gRPC envelope uid=${envelope.uid}, BUS: $busClient")

        val cmdEnv = toHostCommand(envelope)
        if (cmdEnv != null) {
            Log.i(TAG, "Forwarding COMMAND uid=${cmdEnv.uid}")
            val bc = busClient
            if (bc != null) {
                try {
                    bc.send(cmdEnv)
                } catch (t: android.os.DeadObjectException) {
                    Log.w(TAG, "Dead binder on send, requeueing uid=${cmdEnv.uid}")
                    busClient = null
                    pendingCommands.addLast(cmdEnv)
                } catch (t: Throwable) {
                    Log.e(TAG, "Send failed, requeueing uid=${cmdEnv.uid}", t)
                    pendingCommands.addLast(cmdEnv)
                }
            } else {
                Log.w(TAG, "Bus not connected, queueing uid=${cmdEnv.uid}")
                pendingCommands.addLast(cmdEnv)
            }
        } else {
            Log.w(TAG, "Ignoring unsupported envelope")
        }
    }

    private fun maybeFetchHistory() {
        if (busClient == null || grpcGeneration == 0L) return
        if (
            fetchedBusGeneration == busGeneration &&
            fetchedGrpcGeneration == grpcGeneration
        ) return

        fetchedBusGeneration = busGeneration
        fetchedGrpcGeneration = grpcGeneration
        val fetchBusGeneration = busGeneration
        val fetchGrpcGeneration = grpcGeneration
        pendingHistory.clear()
        Log.i(
            TAG,
            "Connections ready; fetching full history " +
                "(bus=$busGeneration, grpc=$grpcGeneration)"
        )
        client.fetch(
            sinceUnixMs = 0L,
            limit = 0,
            onEnvelope = { env ->
                val stillCurrent = synchronized(this) {
                    busGeneration == fetchBusGeneration &&
                        grpcGeneration == fetchGrpcGeneration
                }
                if (stillCurrent) enqueueHistorical(env)
            },
            onError = { t ->
                Log.e(TAG, "Full history fetch failed; live stream remains active", t)
            }
        )
    }

    private fun enqueueHistorical(envelope: FelraxMessage.Envelope) {
        pendingHistory.addLast(envelope)
        if (historyReplayScheduled.compareAndSet(false, true)) {
            historyReplayExecutor.execute { replayNextHistorical() }
        }
    }

    private fun replayNextHistorical() {
        val envelope = pendingHistory.pollFirst()
        if (envelope != null) forwardToHost(envelope)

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
        try {
            busConn?.let { unbindService(it) }
        } catch (_: Throwable) {
        }

        busConn = null
        busClient = null
        pendingHistory.clear()
        historyReplayExecutor.shutdownNow()

        client.stop()

        super.onDestroy()
    }

    override fun onBind(intent: Intent?): IBinder {
        Log.d(TAG, "Plugin bound")
        return Binder()
    }

    fun toHostCommand(env: FelraxMessage.Envelope): FelraxMessage.Envelope? {
        if (env.hasCommand() || env.hasEncrypted()) {
            return env
        }

        if (!env.hasEvent()) {
            return null
        }

        val command = when {
            env.event.hasFeatureAdded() -> {
                FelraxMessage.Command.newBuilder()
                    .setAddFeature(
                        FelraxMessage.AddFeature.newBuilder()
                            .setFeature(env.event.featureAdded.feature)
                            .build()
                    )
                    .build()
            }

            env.event.hasFeatureUpdated() -> {
                FelraxMessage.Command.newBuilder()
                    .setUpdateFeature(
                        FelraxMessage.UpdateFeature.newBuilder()
                            .setFeature(env.event.featureUpdated.feature)
                            .build()
                    )
                    .build()
            }

            env.event.hasFeatureRemoved() -> {
                FelraxMessage.Command.newBuilder()
                    .setRemoveFeature(
                        FelraxMessage.RemoveFeature.newBuilder()
                            .setUid(env.event.featureRemoved.uid)
                            .build()
                    )
                    .build()
            }

            env.event.hasPliUpdated() -> {
                FelraxMessage.Command.newBuilder()
                    .setUpdatePli(
                        FelraxMessage.UpdatePli.newBuilder()
                            .setLocation(env.event.pliUpdated.location)
                            .build()
                    )
                    .build()
            }

            env.event.hasChatMessageSent() -> {
                FelraxMessage.Command.newBuilder()
                    .setSendChatMessage(
                        FelraxMessage.SendChatMessage.newBuilder()
                            .setMessage(env.event.chatMessageSent.message)
                            .build()
                    )
                    .build()
            }

            env.event.hasStreamUpdated() -> {
                FelraxMessage.Command.newBuilder()
                    .setUpdateStream(
                        FelraxMessage.UpdateStream.newBuilder()
                            .setStream(env.event.streamUpdated.stream)
                            .build()
                    )
                    .build()
            }

            env.event.hasWebrtcSignalPublished() -> {
                FelraxMessage.Command.newBuilder()
                    .setPublishWebrtcSignal(
                        FelraxMessage.PublishWebRtcSignal.newBuilder()
                            .setSignal(env.event.webrtcSignalPublished.signal)
                            .build()
                    )
                    .build()
            }

            env.event.hasPictureSent() -> {
                FelraxMessage.Command.newBuilder()
                    .setSendPicture(
                        FelraxMessage.SendPicture.newBuilder()
                            .setPicture(env.event.pictureSent.picture)
                            .build()
                    )
                    .build()
            }

            else -> return null
        }

        return FelraxMessage.Envelope.newBuilder()
            .setVersion(env.version)
            .setUid(UUID.randomUUID().toString())
            .setSenderUid(env.senderUid)
            .setTs(env.ts)
            .setGroup(env.group)
            .setCommand(command)
            .build()
    }

    private companion object {
        const val HISTORY_REPLAY_DELAY_MS = 10L
    }

}

package com.felrax.networkplugin

import android.app.Service
import android.content.Intent
import android.content.ServiceConnection
import android.os.Binder
import android.os.IBinder
import android.util.Log
import com.google.protobuf.Timestamp
import ee.felrax.networkplugin.GrpcClient
import ee.felrax.sdk.FelraxBusClient
import felrax_message.FelraxMessage
import java.util.UUID
import java.util.ArrayDeque

class NetworkPluginService : Service() {

    private val TAG = "felrax-network"

    private lateinit var client: GrpcClient
    private var busClient: FelraxBusClient? = null
    private var busConn: ServiceConnection? = null
    private val pendingCommands = ArrayDeque<FelraxMessage.Envelope>()

    override fun onCreate() {
        super.onCreate()

        client = GrpcClient("212.227.39.208", 50051) { envelope ->
            Log.i(TAG, "gRPC envelope uid=${envelope.uid}, BUS: $busClient")

            val cmdEnv = eventToCommand(envelope)
            if (cmdEnv != null) {
                Log.i(TAG, "Forwarding COMMAND uid=${cmdEnv.uid}")
                if (busClient != null) {
                    busClient?.send(cmdEnv)
                } else {
                    Log.w(TAG, "Bus not connected, queueing uid=${cmdEnv.uid}")
                    pendingCommands.addLast(cmdEnv)
                }
            } else {
                Log.w(TAG, "Ignoring unsupported envelope")
            }
        }

        client.start()

        busConn = FelraxBusClient.connect(
            context = this,
            hostPackage = "ee.felrax.android",
            busHandle = 1L,
            onConnected = { _client ->
                busClient = _client
                Log.i(TAG, "Connected to host bus")

                while (pendingCommands.isNotEmpty()) {
                    val env = pendingCommands.removeFirst()
                    try {
                        _client.send(env)
                    } catch (t: Throwable) {
                        Log.e(TAG, "Failed to send queued env", t)
                        pendingCommands.addFirst(env)
                        break
                    }
                }

                _client.addEventListener { envelope ->
                    Log.d(TAG, "Sending bus env to grpc: ${envelope.uid}")
                    client.sendEnvelope(envelope)
                }
            },
            onError = { t ->
                Log.e(TAG, "connect error", t)
            }
        )
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        return START_STICKY
    }

    override fun onDestroy() {
        try {
            busConn?.let { unbindService(it) }
        } catch (_: Throwable) {}

        busConn = null
        busClient = null

        client.stop()

        super.onDestroy()
    }

    override fun onBind(intent: Intent?): IBinder {
        Log.d(TAG, "Plugin bound")
        return Binder()
    }

    private fun eventToCommand(env: FelraxMessage.Envelope): FelraxMessage.Envelope? {
        if (!env.hasEvent()) return null

        val uid = UUID.randomUUID().toString()

        return when {
            env.event.hasFeatureAdded() -> {
                val feature = env.event.featureAdded.feature

                FelraxMessage.Envelope.newBuilder()
                    .setVersion(env.version)
                    .setUid(uid)
                    .setSenderUid(env.senderUid)
                    .setTs(env.ts)
                    .setGroup(env.group)
                    .setCommand(
                        FelraxMessage.Command.newBuilder()
                            .setAddFeature(
                                FelraxMessage.AddFeature.newBuilder()
                                    .setFeature(feature)
                                    .build()
                            )
                            .build()
                    )
                    .build()
            }

            env.event.hasFeatureRemoved() -> {
                val uidToRemove = env.event.featureRemoved.uid

                FelraxMessage.Envelope.newBuilder()
                    .setVersion(env.version)
                    .setUid(uid)
                    .setSenderUid(env.senderUid)
                    .setTs(env.ts)
                    .setGroup(env.group)
                    .setCommand(
                        FelraxMessage.Command.newBuilder()
                            .setRemoveFeature(
                                FelraxMessage.RemoveFeature.newBuilder()
                                    .setUid(uidToRemove)
                                    .build()
                            )
                            .build()
                    )
                    .build()
            }

            env.event.hasChatMessage() -> {
                FelraxMessage.Envelope.newBuilder()
                    .setVersion(env.version)
                    .setUid(env.uid)
                    .setSenderUid(env.senderUid)
                    .setTs(env.ts)
                    .setGroup(env.group)
                    .setCommand(
                        FelraxMessage.Command.newBuilder()
                            .setChatMessage(env.event.chatMessage)
                            .build()
                    )
                    .build()
            }

            else -> null
        }
    }
}

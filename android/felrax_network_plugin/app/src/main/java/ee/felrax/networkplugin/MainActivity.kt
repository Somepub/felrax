package com.felrax.networkplugin

import android.app.Activity
import android.content.ServiceConnection
import android.os.Bundle
import android.util.Log
import com.google.protobuf.Timestamp
import ee.felrax.networkplugin.GrpcClient
import ee.felrax.sdk.FelraxBusClient
import felrax_message.FelraxMessage
import java.util.UUID

class MainActivity : Activity() {

    private val TAG = "felrax-network"
    private lateinit var client: GrpcClient
    private var busClient: FelraxBusClient? = null
    private var busConn: ServiceConnection? = null

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)

        client = GrpcClient("192.168.1.42", 50051) { envelope ->
            Log.i(TAG, "RECV envelope uid=${envelope.uid}, BUS: ${busClient}")
            val cmdEnv = eventToCommand(envelope)
            if (cmdEnv != null) {
                Log.i(TAG, "Forwarding COMMAND uid=${cmdEnv.uid}")
                busClient?.send(cmdEnv)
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

                _client.addEventListener { envelope ->
                    try {
                        Log.i(TAG, "Bus event uid=${envelope.uid} -> forwarding to gRPC")
                        client.sendEnvelope(envelope)
                    } catch (t: Throwable) {
                        Log.e(TAG, "Failed to forward envelope", t)
                    }
                }
            },
            onError = { t ->
                Log.e(TAG, "connect error", t)
            }
        )

        val env = FelraxMessage.Envelope.newBuilder()
            .setVersion(FelraxMessage.Version.VERSION_1)
            .setUid(UUID.randomUUID().toString())
            .setTs(Timestamp.newBuilder().setSeconds(System.currentTimeMillis() / 1000))
            .setSenderUid("android-client-1")
            .setCommand(
                FelraxMessage.Command.newBuilder()
                    .setAddFeature(
                        FelraxMessage.AddFeature.newBuilder()
                            .setFeature(
                                FelraxMessage.Feature.newBuilder()
                                    .setUid("f-" + System.currentTimeMillis())
                                    .setPos(FelraxMessage.Point.newBuilder().setLat(59.437).setLon(24.7536))
                                    .build()
                            )
                            .build()
                    )
                    .build()
            )
            .build()

        client.sendEnvelope(env)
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

            else -> null
        }
    }

    override fun onStop() {
        super.onStop()
        try {
            busConn?.let { unbindService(it) }
        } catch (_: Throwable) {}
        busConn = null
        busClient = null
    }

    override fun onDestroy() {
        super.onDestroy()
        client.stop()
    }
}

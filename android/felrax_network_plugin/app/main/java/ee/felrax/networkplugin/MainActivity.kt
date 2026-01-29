package com.felrax.networkplugin

import android.app.Activity
import android.os.Bundle
import android.util.Log
import ee.felrax.sdk.FelraxBusClient
import java.util.UUID

class MainActivity : Activity() {

    private var client: FelraxBusClient? = null

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)

        FelraxBusClient.connect(
            context = this,
            hostPackage = "ee.felrax.android",
            busHandle = 1L,
            onConnected = { c ->
                client = c
                Log.i("PLUGIN", "connected")

                c.addEventListener { env ->
                    Log.i("PLUGIN", "event ${env.bodyCase} uid=${env.uid}")
                }

                val env = FelraxBusClient.makeAddPointEnvelope(
                    senderUid = "felrax-network-plugin",
                    featureUid = UUID.randomUUID().toString(),
                    lat = 59.437,
                    lon = 24.7536,
                    rgba = 0xffffffff.toInt(),
                    size = 12f
                )

                val ack = c.send(env)
                Log.i("PLUGIN", "ack ${ack.bodyCase} uid=${ack.uid}")
            },
            onError = { t ->
                Log.e("PLUGIN", "connect error", t)
            }
        )
    }

    override fun onDestroy() {
        client?.close()
        super.onDestroy()
    }
}

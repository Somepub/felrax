package com.felrax.networkplugin

import android.util.Base64
import android.util.Log
import com.google.protobuf.ByteString
import ee.felrax.sdk.FelraxPluginClient
import felrax_discovery.FelraxDiscovery
import org.json.JSONArray
import org.json.JSONObject
import java.security.SecureRandom
import java.util.UUID
import java.util.concurrent.Executors
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.ScheduledFuture
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean

/** Publishes signed discovery records through the active Felrax transport. */
internal class DiscoveryPublisher(
    private val api: () -> FelraxPluginClient?
) : AutoCloseable {

    private val executor =
        Executors.newSingleThreadScheduledExecutor {
            Thread(it, "felrax-discovery").apply {
                isDaemon = true
            }
        }

    private val secureRandom = SecureRandom()
    private val discoveryId = UUID.randomUUID().toString()
    private val seenDiscoveryIds = ConcurrentHashMap.newKeySet<String>()
    private val responseScheduled = AtomicBoolean(false)

    @Volatile
    private var lastPublishedAtMillis = 0L

    private var task: ScheduledFuture<*>? = null

    fun start() {
        task = executor.scheduleWithFixedDelay(
            ::publish,
            0,
            360,
            TimeUnit.SECONDS
        )
    }

    fun publishNow() {
        executor.execute(::publish)
    }

    fun observeAnnouncement(remoteDiscoveryId: String) {
        if (
            remoteDiscoveryId.isEmpty() ||
            remoteDiscoveryId == discoveryId ||
            !seenDiscoveryIds.add(remoteDiscoveryId) ||
            !responseScheduled.compareAndSet(false, true)
        ) return
        executor.execute(::publishResponseWhenDue)
    }

    private fun publishResponseWhenDue() {
        val remaining =
            MIN_RESPONSE_INTERVAL_MILLIS -
                (System.currentTimeMillis() - lastPublishedAtMillis)
        if (remaining > 0) {
            executor.schedule(
                ::publishResponseWhenDue,
                remaining,
                TimeUnit.MILLISECONDS
            )
            return
        }
        responseScheduled.set(false)
        publish()
    }

    private fun publish() {
        try {
            val client = api() ?: return

            val now = System.currentTimeMillis() / 1_000

            val deviceJson =
                client.request(
                    "createDiscoveryAnnouncement",
                    JSONObject()
                        .put("discoveryId", discoveryId)
                        .put(
                            "capabilities",
                            JSONArray(
                                listOf(
                                    "network",
                                    "presence"
                                )
                            )
                        )
                        .put("expiresAt", now + 600)
                )
                    .getJSONObject("device")

            val device =
                FelraxDiscovery.DeviceAnnouncement.newBuilder()
                    .setDiscoveryId(
                        deviceJson.getString("discoveryId")
                    )
                    .setDeviceId(
                        deviceJson.getString("deviceId")
                    )
                    .setDisplayName(
                        deviceJson.getString("displayName")
                    )
                    .setSigningPublicKey(
                        byteString(
                            deviceJson.getJSONArray(
                                "signingPublicKey"
                            )
                        )
                    )
                    .setEncryptionPublicKey(
                        byteString(
                            deviceJson.getJSONArray(
                                "encryptionPublicKey"
                            )
                        )
                    )
                    .addAllCapabilities(
                        stringList(
                            deviceJson.getJSONArray(
                                "capabilities"
                            )
                        )
                    )
                    .setExpiresAt(
                        deviceJson.getLong("expiresAt")
                    )
                    .setSignature(
                        byteString(
                            deviceJson.getJSONArray(
                                "signature"
                            )
                        )
                    )
                    .build()

            val packet =
                FelraxDiscovery.DiscoveryPacket.newBuilder()
                    .setVersion(1)
                    .setPacketId(
                        ByteString.copyFrom(
                            ByteArray(16).also(secureRandom::nextBytes)
                        )
                    )
                    .setAnnouncement(device)
                    .build()

            client.request(
                "publishDiscoveryPacket",
                JSONObject().put(
                    "packetBase64",
                    Base64.encodeToString(
                        packet.toByteArray(),
                        Base64.NO_WRAP
                    )
                )
            )
            lastPublishedAtMillis = System.currentTimeMillis()
        } catch (t: Throwable) {
            Log.w(
                TAG,
                "Failed to publish discovery announcement",
                t
            )
        }
    }

    private fun byteString(
        array: JSONArray
    ): ByteString =
        ByteString.copyFrom(
            ByteArray(array.length()) {
                array.getInt(it).toByte()
            }
        )

    private fun stringList(
        array: JSONArray
    ): List<String> =
        List(array.length()) {
            array.getString(it)
        }

    override fun close() {
        task?.cancel(true)
        task = null
        executor.shutdownNow()
    }

    private companion object {
        const val TAG = "felrax-plugin-network"
        const val MIN_RESPONSE_INTERVAL_MILLIS = 30_000L
    }
}

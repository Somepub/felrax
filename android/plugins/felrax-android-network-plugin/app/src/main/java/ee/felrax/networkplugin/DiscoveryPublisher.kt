package com.felrax.networkplugin

import android.util.Base64
import android.util.Log
import ee.felrax.sdk.FelraxPluginClient
import felrax_message.FelraxMessage
import org.json.JSONArray
import org.json.JSONObject
import java.security.SecureRandom
import java.util.UUID
import java.util.concurrent.Executors
import java.util.concurrent.ScheduledFuture
import java.util.concurrent.TimeUnit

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

    private var task: ScheduledFuture<*>? = null

    fun start() {
        task = executor.scheduleWithFixedDelay(
            ::publish,
            0,
            60,
            TimeUnit.SECONDS
        )
    }

    fun publishNow() {
        executor.execute(::publish)
    }

    fun publishInvite(request: JSONObject) {
        executor.execute {
            try {
                val client = api() ?: return@execute

                val invite = buildInvite(request)

                val packet =
                    FelraxMessage.DiscoveryPacket.newBuilder()
                        .setVersion(1)
                        .setPacketId(
                            com.google.protobuf.ByteString.copyFrom(
                                ByteArray(16).also(secureRandom::nextBytes)
                            )
                        )
                        .setInvite(invite)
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

                Log.i(
                    TAG,
                    "Discovery invite published " +
                        "group=${request.optString("groupId")} " +
                        "discovery=${request.optString("discoveryId")}"
                )
            } catch (t: Throwable) {
                Log.e(
                    TAG,
                    "Failed to publish discovery invite",
                    t
                )
            }
        }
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
                        .put("expiresAt", now + 75)
                )
                    .getJSONObject("device")

            val device =
                FelraxMessage.NearbyDevice.newBuilder()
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
                    .setMlsKeyPackage(
                        byteString(
                            deviceJson.getJSONArray(
                                "mlsKeyPackage"
                            )
                        )
                    )
                    .build()

            val packet =
                FelraxMessage.DiscoveryPacket.newBuilder()
                    .setVersion(1)
                    .setPacketId(
                        com.google.protobuf.ByteString.copyFrom(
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
        } catch (t: Throwable) {
            Log.w(
                TAG,
                "Failed to publish discovery announcement",
                t
            )
        }
    }

    private fun buildInvite(
        request: JSONObject
    ): FelraxMessage.NearbyInvite {
        val builder =
            FelraxMessage.NearbyInvite.newBuilder()
                .setDiscoveryId(
                    request.getString("discoveryId")
                )
                .setGroupId(
                    com.google.protobuf.ByteString.copyFrom(
                        parseGroupId(
                            request.getString("groupId")
                        )
                    )
                )
                .setCommit(
                    jsonByteString(
                        request.get("commit")
                    )
                )
                .setWelcome(
                    jsonByteString(
                        request.get("welcome")
                    )
                )
                .setGroupName(
                    request.getString("groupName")
                )
                .setOwnerDeviceId(
                    request.getString("ownerDeviceId")
                )
                .setSenderDeviceId(
                    request.getString("senderDeviceId")
                )
                .setSenderSigningPublicKey(
                    jsonByteString(
                        request.get(
                            "senderSigningPublicKey"
                        )
                    )
                )
                .setSignature(
                    jsonByteString(
                        request.get("signature")
                    )
                )

        val members =
            request.getJSONObject("members")

        val keys = members.keys()

        while (keys.hasNext()) {
            val key = keys.next()
            val member = members.getJSONObject(key)

            builder.addMembers(
                FelraxMessage.NearbyGroupMember
                    .newBuilder()
                    .setDeviceId(
                        member.getString("deviceId")
                    )
                    .setDisplayName(
                        member.getString("displayName")
                    )
                    .setSigningPublicKey(
                        jsonByteString(
                            member.get(
                                "signingPublicKey"
                            )
                        )
                    )
                    .setEncryptionPublicKey(
                        jsonByteString(
                            member.get(
                                "encryptionPublicKey"
                            )
                        )
                    )
                    .setRole(
                        when (
                            member.optString(
                                "role",
                                "member"
                            )
                        ) {
                            "owner" -> 1
                            "admin" -> 2
                            "observer" -> 4
                            else -> 3
                        }
                    )
                    .setJoinedAt(
                        member.getLong("joinedAt")
                    )
                    .build()
            )
        }

        return builder.build()
    }

    private fun byteString(
        array: JSONArray
    ): com.google.protobuf.ByteString =
        com.google.protobuf.ByteString.copyFrom(
            ByteArray(array.length()) {
                array.getInt(it).toByte()
            }
        )

    private fun jsonByteString(
        value: Any
    ): com.google.protobuf.ByteString {
        return when (value) {
            is JSONArray -> byteString(value)

            is String ->
                com.google.protobuf.ByteString.copyFrom(
                    Base64.decode(
                        value,
                        Base64.DEFAULT
                    )
                )

            else ->
                throw IllegalArgumentException(
                    "Unsupported byte value type: ${value::class.java.name}"
                )
        }
    }

    private fun stringList(
        array: JSONArray
    ): List<String> =
        List(array.length()) {
            array.getString(it)
        }

    private fun parseGroupId(
        value: String
    ): ByteArray {
        val hex =
            value
                .removePrefix("0x")
                .replace("-", "")

        require(hex.length == 32) {
            "invalid group ID: $value"
        }

        return ByteArray(16) { index ->
            hex.substring(
                index * 2,
                index * 2 + 2
            )
                .toInt(16)
                .toByte()
        }
    }

    override fun close() {
        task?.cancel(true)
        task = null
        executor.shutdownNow()
    }

    private companion object {
        const val TAG = "felrax-network"
    }
}

package com.felrax.networkplugin

import android.util.Base64
import ee.felrax.sdk.FelraxPluginClient
import felrax_message.FelraxMessage
import org.json.JSONArray
import org.json.JSONObject
import java.io.ByteArrayOutputStream
import java.security.SecureRandom
import java.util.UUID
import java.util.concurrent.Executors
import java.util.concurrent.ScheduledFuture
import java.util.concurrent.TimeUnit

/** Publishes signed discovery records through the active Felrax transport. */
internal class DiscoveryPublisher(private val api: () -> FelraxPluginClient?) : AutoCloseable {
    private val executor = Executors.newSingleThreadScheduledExecutor { Thread(it, "felrax-discovery").apply { isDaemon = true } }
    private val discoveryId = UUID.randomUUID().toString()
    private var task: ScheduledFuture<*>? = null

    fun start() { task = executor.scheduleWithFixedDelay(::publish, 0, 60, TimeUnit.SECONDS) }
    fun publishNow() { executor.execute(::publish) }

    private fun publish() {
        val client = api() ?: return
        val now = System.currentTimeMillis() / 1_000
        val device = client.request("createDiscoveryAnnouncement", JSONObject()
            .put("discoveryId", discoveryId)
            .put("capabilities", JSONArray(listOf("network", "presence")))
            .put("expiresAt", now + 75)).getJSONObject("device")
        val packet = ProtoWriter().apply {
            uint(1, 1); bytes(2, ByteArray(16).also(SecureRandom()::nextBytes)); bytes(10, announcement(device))
        }.toByteArray()
        val envelope = FelraxMessage.Envelope.newBuilder()
            .setVersion(FelraxMessage.Version.VERSION_1)
            .setTransportUid(com.google.protobuf.ByteString.copyFrom(ByteArray(16).also(SecureRandom()::nextBytes)))
            .setGroupId(com.google.protobuf.ByteString.copyFrom(ByteArray(16)))
            .setDiscovery(FelraxMessage.DiscoveryPayload.newBuilder()
                .setPacket(com.google.protobuf.ByteString.copyFrom(packet)))
            .build()
        client.sendNetworkEnvelope(envelope.toByteArray())
    }

    override fun close() { task?.cancel(true); executor.shutdownNow() }

    private fun announcement(device: JSONObject): ByteArray = ProtoWriter().apply {
        string(1, device.getString("discoveryId")); string(2, device.getString("deviceId")); string(3, device.getString("displayName"))
        bytes(4, values(device.getJSONArray("signingPublicKey"))); bytes(5, values(device.getJSONArray("encryptionPublicKey")))
        device.getJSONArray("capabilities").forEachString { string(6, it) }; uint(7, device.getLong("expiresAt"))
        bytes(8, values(device.getJSONArray("signature"))); bytes(9, values(device.getJSONArray("mlsKeyPackage")))
    }.toByteArray()
    private fun values(array: JSONArray) = ByteArray(array.length()) { array.getInt(it).toByte() }
    private fun JSONArray.forEachString(action: (String) -> Unit) { for (i in 0 until length()) action(getString(i)) }
}

private class ProtoWriter {
    private val out = ByteArrayOutputStream()
    fun uint(field: Int, value: Long) { tag(field, 0); varint(value) }
    fun bytes(field: Int, value: ByteArray) { tag(field, 2); varint(value.size.toLong()); out.write(value) }
    fun string(field: Int, value: String) = bytes(field, value.toByteArray())
    fun toByteArray() = out.toByteArray()
    private fun tag(field: Int, wire: Int) = varint(((field shl 3) or wire).toLong())
    private fun varint(number: Long) { var value = number; while (value and -128L != 0L) { out.write((value.toInt() and 127) or 128); value = value ushr 7 }; out.write(value.toInt()) }
}

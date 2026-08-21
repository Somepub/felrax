package com.felrax.networkplugin

import felrax_message.FelraxMessage
import java.util.ArrayDeque

/** A byte-accounted queue that cannot retain an unbounded transport backlog. */
internal class BoundedEnvelopeQueue(
    private val maxItems: Int,
    private val maxBytes: Long
) {
    private val entries = ArrayDeque<FelraxMessage.Envelope>()
    private var retainedBytes = 0L

    @Synchronized
    fun addLast(envelope: FelraxMessage.Envelope): AddResult =
        add(envelope, atFront = false)

    @Synchronized
    fun addFirst(envelope: FelraxMessage.Envelope): AddResult =
        add(envelope, atFront = true)

    @Synchronized
    fun pollFirst(): FelraxMessage.Envelope? {
        val envelope = entries.pollFirst() ?: return null
        retainedBytes -= envelope.serializedSize.toLong()
        return envelope
    }

    @Synchronized
    fun drain(): List<FelraxMessage.Envelope> = buildList(entries.size) {
        while (true) add(pollFirst() ?: break)
    }

    @Synchronized
    fun clear() {
        entries.clear()
        retainedBytes = 0
    }

    @Synchronized
    fun isNotEmpty(): Boolean = entries.isNotEmpty()

    @Synchronized
    fun size(): Int = entries.size

    private fun add(
        envelope: FelraxMessage.Envelope,
        atFront: Boolean
    ): AddResult {
        val envelopeBytes = envelope.serializedSize.toLong()
        if (envelopeBytes > maxBytes) return AddResult(accepted = false, dropped = 0)

        var dropped = 0
        while (
            entries.isNotEmpty() &&
            (entries.size >= maxItems || retainedBytes + envelopeBytes > maxBytes)
        ) {
            val removed = if (atFront) entries.removeLast() else entries.removeFirst()
            retainedBytes -= removed.serializedSize.toLong()
            dropped += 1
        }

        if (atFront) entries.addFirst(envelope) else entries.addLast(envelope)
        retainedBytes += envelopeBytes
        return AddResult(accepted = true, dropped = dropped)
    }

    data class AddResult(val accepted: Boolean, val dropped: Int)
}

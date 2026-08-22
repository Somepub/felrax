package com.felrax.networkplugin

import ee.felrax.networkplugin.NetworkIngressSource
import felrax_message.FelraxMessage
import java.util.ArrayDeque

/** A byte-accounted queue that cannot retain an unbounded transport backlog. */
internal class BoundedEnvelopeQueue(
    private val maxItems: Int,
    private val maxBytes: Long
) {
    data class Entry(
        val envelope: FelraxMessage.Envelope,
        val source: NetworkIngressSource
    )

    private val entries = ArrayDeque<Entry>()
    private var retainedBytes = 0L

    @Synchronized
    fun addLast(envelope: FelraxMessage.Envelope, source: NetworkIngressSource): AddResult =
        add(Entry(envelope, source), atFront = false)

    @Synchronized
    fun addFirst(envelope: FelraxMessage.Envelope, source: NetworkIngressSource): AddResult =
        add(Entry(envelope, source), atFront = true)

    @Synchronized
    fun pollFirst(): Entry? {
        val entry = entries.pollFirst() ?: return null
        retainedBytes -= entry.envelope.serializedSize.toLong()
        return entry
    }

    @Synchronized
    fun drain(): List<Entry> = buildList(entries.size) {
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
        entry: Entry,
        atFront: Boolean
    ): AddResult {
        val envelopeBytes = entry.envelope.serializedSize.toLong()
        if (envelopeBytes > maxBytes) return AddResult(accepted = false, dropped = 0)

        var dropped = 0
        while (
            entries.isNotEmpty() &&
            (entries.size >= maxItems || retainedBytes + envelopeBytes > maxBytes)
        ) {
            val removed = if (atFront) entries.removeLast() else entries.removeFirst()
            retainedBytes -= removed.envelope.serializedSize.toLong()
            dropped += 1
        }

        if (atFront) entries.addFirst(entry) else entries.addLast(entry)
        retainedBytes += envelopeBytes
        return AddResult(accepted = true, dropped = dropped)
    }

    data class AddResult(val accepted: Boolean, val dropped: Int)
}

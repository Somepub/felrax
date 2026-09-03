package ee.felrax.android

/** Execute [block] and silently catch any exception. */
inline fun safely(block: () -> Unit) = try { block() } catch (_: Exception) {}

/**
 * Shared H.264 / Annex-B utilities used by both Iroh and RTP senders.
 */
object H264Utils {

    /**
     * Split an Annex-B H.264 bitstream into individual NAL units.
     * Handles both 3-byte (0x00 0x00 0x01) and 4-byte (0x00 0x00 0x00 0x01) start codes.
     */
    fun splitAnnexB(data: ByteArray): List<ByteArray> {
        val out = mutableListOf<ByteArray>()
        var start = -1
        var i = 0
        while (i <= data.size - 3) {
            val is3Byte = data[i] == 0.toByte() &&
                data[i + 1] == 0.toByte() &&
                data[i + 2] == 1.toByte()

            val is4Byte = !is3Byte && i + 3 < data.size &&
                data[i] == 0.toByte() &&
                data[i + 1] == 0.toByte() &&
                data[i + 2] == 0.toByte() &&
                data[i + 3] == 1.toByte()

            if (is3Byte || is4Byte) {
                if (start >= 0) out.add(data.sliceArray(start until i))
                start = if (is4Byte) i + 4 else i + 3
                i = start
            } else {
                i++
            }
        }
        if (start >= 0 && start < data.size) {
            out.add(data.sliceArray(start until data.size))
        }
        return out.filter { it.isNotEmpty() }
    }

    /**
     * Extract SPS (NAL type 7) and PPS (NAL type 8) from an Annex-B buffer.
     * Typically called when the encoder outputs BUFFER_FLAG_CODEC_CONFIG.
     */
    inline fun extractSpsPps(
        data: ByteArray,
        onSps: (ByteArray) -> Unit,
        onPps: (ByteArray) -> Unit,
    ) {
        for (nal in splitAnnexB(data)) {
            when (nal[0].toInt() and 0x1F) {
                7 -> onSps(nal)
                8 -> onPps(nal)
            }
        }
    }
}

package ee.felrax.android

inline fun safely(block: () -> Unit) = try { block() } catch (_: Exception) {}

object H264Utils {

    fun splitNals(data: ByteArray): List<ByteArray> {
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
        if (start >= 0) {
            if (start < data.size) out.add(data.sliceArray(start until data.size))
            return out.filter { it.isNotEmpty() }
        }

        var offset = 0
        while (offset + 4 <= data.size) {
            val length = ((data[offset].toInt() and 0xff) shl 24) or
                ((data[offset + 1].toInt() and 0xff) shl 16) or
                ((data[offset + 2].toInt() and 0xff) shl 8) or
                (data[offset + 3].toInt() and 0xff)
            if (length <= 0 || offset + 4 + length > data.size) {
                out.clear()
                break
            }
            out.add(data.copyOfRange(offset + 4, offset + 4 + length))
            offset += 4 + length
        }
        if (out.isEmpty() && data.isNotEmpty()) out.add(data.copyOf())
        return out
    }

    inline fun extractSpsPps(
        data: ByteArray,
        onSps: (ByteArray) -> Unit,
        onPps: (ByteArray) -> Unit,
    ) {
        for (nal in splitNals(data)) {
            when (nal[0].toInt() and 0x1F) {
                7 -> onSps(nal)
                8 -> onPps(nal)
            }
        }
    }
}

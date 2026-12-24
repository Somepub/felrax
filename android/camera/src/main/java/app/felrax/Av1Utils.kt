package app.felrax

internal object Av1Utils {
    private val temporalDelimiter = byteArrayOf(0x12, 0x00)

    fun sequenceHeader(data: ByteArray): ByteArray? {
        val obuData = configurationObus(data)
        var offset = 0
        while (offset < obuData.size) {
            val header = obuData[offset].toInt() and 0xff
            if (header and 0x81 != 0) return null
            val type = header ushr 3 and 0x0f
            val extensionSize = if (header and 0x04 != 0) 1 else 0
            val sizeOffset = offset + 1 + extensionSize
            if (sizeOffset > obuData.size) return null
            val payloadLength: Int
            val lebLength: Int
            if (header and 0x02 != 0) {
                val parsed = readLeb128(obuData, sizeOffset) ?: return null
                payloadLength = parsed.first
                lebLength = parsed.second
            } else {
                val nextDelimiter = findTemporalDelimiter(obuData, sizeOffset)
                if (nextDelimiter < 0) {
                    return if (type == 1) obuData.copyOfRange(offset, obuData.size) else null
                }
                payloadLength = nextDelimiter - sizeOffset
                lebLength = 0
            }
            val end = sizeOffset + lebLength + payloadLength
            if (end > obuData.size) return null
            if (type == 1) return obuData.copyOfRange(offset, end)
            offset = end
        }
        return null
    }

    fun sequenceHeaderUnit(sequenceHeader: ByteArray): ByteArray =
        temporalDelimiter + sequenceHeader

    fun temporalUnit(data: ByteArray, header: ByteArray?): ByteArray {
        val hasDelimiter = data.isNotEmpty() && ((data[0].toInt() ushr 3) and 0x0f) == 2
        val hasSequenceHeader = sequenceHeader(data) != null
        val prefixSize = (if (hasDelimiter) 0 else temporalDelimiter.size) +
            (if (header != null && !hasSequenceHeader) header.size else 0)
        val result = ByteArray(prefixSize + data.size)
        var offset = 0
        if (!hasDelimiter) {
            temporalDelimiter.copyInto(result, offset)
            offset += temporalDelimiter.size
        }
        if (header != null && !hasSequenceHeader) {
            header.copyInto(result, offset)
            offset += header.size
        }
        data.copyInto(result, offset)
        return result
    }

    private fun configurationObus(data: ByteArray): ByteArray =
        if (data.size >= 4 && data[0].toInt() and 0x80 != 0 && data[0].toInt() and 0x7f == 1) {
            data.copyOfRange(4, data.size)
        } else {
            data
        }

    private fun readLeb128(data: ByteArray, start: Int): Pair<Int, Int>? {
        var value = 0L
        for (index in 0 until 5) {
            val position = start + index
            if (position >= data.size) return null
            val byte = data[position].toInt() and 0xff
            value = value or ((byte and 0x7f).toLong() shl (index * 7))
            if (byte and 0x80 == 0) {
                if (value > 1_048_576) return null
                return value.toInt() to index + 1
            }
        }
        return null
    }

    private fun findTemporalDelimiter(data: ByteArray, start: Int): Int {
        var index = start
        while (index + 1 < data.size) {
            if (data[index] == temporalDelimiter[0] && data[index + 1] == temporalDelimiter[1]) {
                return index
            }
            index++
        }
        return -1
    }
}

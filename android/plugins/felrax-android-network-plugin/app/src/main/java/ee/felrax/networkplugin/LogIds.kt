package ee.felrax.networkplugin

import com.google.protobuf.ByteString

internal fun ByteString.shortLogId(): String {
    val bytes = toByteArray()
    val edgeBytes = 4
    if (bytes.isEmpty()) return "none"
    if (bytes.size <= edgeBytes * 2) {
        return bytes.joinToString("") { "%02x".format(it.toInt() and 0xff) }
    }
    val prefix = bytes.take(edgeBytes).joinToString("") { "%02x".format(it.toInt() and 0xff) }
    val suffix = bytes.takeLast(edgeBytes).joinToString("") { "%02x".format(it.toInt() and 0xff) }
    return "$prefix…$suffix"
}

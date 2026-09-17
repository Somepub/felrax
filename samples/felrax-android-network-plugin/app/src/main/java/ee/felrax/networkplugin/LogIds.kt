package ee.felrax.networkplugin

import com.google.protobuf.ByteString
import felrax_message.FelraxMessage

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

internal fun FelraxMessage.Envelope.compactLog(): String {
    val bodyBytes = when (bodyCase) {
        FelraxMessage.Envelope.BodyCase.MLS -> mls.serializedSize
        FelraxMessage.Envelope.BodyCase.STATIC_GROUP -> staticGroup.serializedSize
        FelraxMessage.Envelope.BodyCase.TRANSPORT -> transport.serializedSize
        FelraxMessage.Envelope.BodyCase.DISCOVERY -> discovery.serializedSize
        FelraxMessage.Envelope.BodyCase.REPLAY_STATUS -> replayStatus.serializedSize
        FelraxMessage.Envelope.BodyCase.ACK -> ack.serializedSize
        else -> 0
    }
    return "id=${transportUid.shortLogId()} group=${groupId.shortLogId()} " +
        "type=${bodyCase.name.lowercase()} payload=${bodyBytes}B env=${serializedSize}B"
}

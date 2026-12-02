package ee.felrax.runtime

import org.json.JSONObject

enum class FelraxNotificationKind(val wireName: String) {
    MAP_OBJECT("mapObject"),
    CHAT("chat"),
    GROUP_INVITE("groupInvite"),
    GROUP_CHANGE("groupChange"),
    VIDEO_STREAM("videoStream"),
    UNKNOWN("");

    companion object {
        fun fromWireName(value: String): FelraxNotificationKind =
            entries.firstOrNull { it.wireName == value && it != UNKNOWN } ?: UNKNOWN
    }
}

data class FelraxNotification(
    val id: String,
    val kind: FelraxNotificationKind,
    val title: String,
    val body: String,
    val createdAt: Long,
) {
    internal companion object {
        fun fromJson(bytes: ByteArray): FelraxNotification {
            val json = JSONObject(bytes.toString(Charsets.UTF_8))
            return FelraxNotification(
                id = json.optString("id"),
                kind = FelraxNotificationKind.fromWireName(json.optString("kind")),
                title = json.optString("title"),
                body = json.optString("body"),
                createdAt = json.optLong("createdAt"),
            )
        }
    }
}

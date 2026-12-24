package app.felrax

import android.media.MediaCodecInfo
import android.media.MediaCodecList
import android.os.Build

internal object AndroidVideoCodecs {
    private const val AVC_MIME = "video/avc"
    private const val AV1_MIME = "video/av01"
    private const val VP8_MIME = "video/x-vnd.on2.vp8"

    private val legacyHardwarePrefixes = listOf(
        "omx.qcom.", "omx.qualcomm.", "omx.exynos.", "omx.mtk.",
        "omx.hisi.", "omx.rk.", "omx.nvidia.", "omx.brcm.",
        "omx.intel.", "omx.sec.", "c2.qti.", "c2.exynos.",
        "c2.mtk.", "c2.hisi.", "c2.rk.", "c2.nvidia.",
        "c2.intel.", "c2.brcm.", "c2.sec.",
    )

    fun mime(codec: VideoCodec): String = when (codec) {
        VideoCodec.H264 -> AVC_MIME
        VideoCodec.AV1 -> AV1_MIME
        VideoCodec.VP8 -> VP8_MIME
    }

    fun encoders(codec: VideoCodec): List<MediaCodecInfo> = codecs(codec, encoder = true)

    fun decoders(codec: VideoCodec): List<MediaCodecInfo> = codecs(codec, encoder = false)

    fun isHardwareCodec(codec: MediaCodecInfo): Boolean {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            return codec.isHardwareAccelerated && !codec.isSoftwareOnly
        }

        val name = codec.name.lowercase()
        return legacyHardwarePrefixes.any { prefix -> name.startsWith(prefix) }
    }

    private fun codecs(codec: VideoCodec, encoder: Boolean): List<MediaCodecInfo> =
        MediaCodecList(MediaCodecList.REGULAR_CODECS).codecInfos
            .filter { it.isEncoder == encoder }
            .filter { candidate ->
                candidate.supportedTypes.any { it.equals(mime(codec), ignoreCase = true) }
            }
            .mapNotNull { candidate ->
                val hardware = isHardwareCodec(candidate)
                if (!hardware && codec != VideoCodec.VP8) {
                    null
                } else {
                    candidate to priority(candidate, hardware, codec)
                }
            }
            .sortedBy { (_, priority) -> priority }
            .map { (candidate, _) -> candidate }

    private fun priority(codec: MediaCodecInfo, hardware: Boolean, videoCodec: VideoCodec): Int {
        if (videoCodec == VideoCodec.VP8) {
            return if (hardware) 0 else 1
        }

        val name = codec.name.lowercase()
        return when {
            name.startsWith("c2.") -> 0
            name.startsWith("omx.") -> 1
            else -> 2
        }
    }
}

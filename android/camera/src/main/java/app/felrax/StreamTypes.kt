package app.felrax

import android.hardware.camera2.CameraDevice
import android.hardware.camera2.CameraCaptureSession
import android.media.MediaCodec

enum class StreamMode { RTP_UDP, IROH }
enum class VideoCodec { H264, AV1, VP8 }

data class CameraConfig(
    val fps: Int,
    val bitrate: Int,
    val width: Int,
    val height: Int,
    val iFrameInterval: Int,
    val frontCamera: Boolean,
    val codec: VideoCodec,
) {
    companion object {
        fun load(): CameraConfig = CameraConfig(
            fps = CameraSender.getTargetFps(),
            bitrate = CameraSender.getTargetBitrate(),
            width = CameraSender.getTargetWidth(),
            height = CameraSender.getTargetHeight(),
            iFrameInterval = CameraSender.getIFrameInterval(),
            frontCamera = CameraSender.isFrontCamera(),
            codec = VideoCodec.entries.getOrElse(CameraSender.getVideoCodec()) { VideoCodec.VP8 },
        )
    }
}

data class StreamingSession(
    val camera: CameraDevice,
    val captureSession: CameraCaptureSession,
    val codec: MediaCodec,
)

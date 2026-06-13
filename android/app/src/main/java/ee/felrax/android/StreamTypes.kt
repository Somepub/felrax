package ee.felrax.android

import android.hardware.camera2.CameraDevice
import android.hardware.camera2.CameraCaptureSession
import android.media.MediaCodec

/** Streaming mode. */
enum class StreamMode { RTP_UDP, IROH }

/** Immutable camera / encoder configuration loaded from Rust. */
data class CameraConfig(
    val fps: Int,
    val bitrate: Int,
    val width: Int,
    val height: Int,
    val iFrameInterval: Int,
    val frontCamera: Boolean,
) {
    companion object {
        fun load(): CameraConfig = CameraConfig(
            fps = CameraIrohSender.getTargetFps(),
            bitrate = CameraIrohSender.getTargetBitrate(),
            width = CameraIrohSender.getTargetWidth(),
            height = CameraIrohSender.getTargetHeight(),
            iFrameInterval = CameraIrohSender.getIFrameInterval(),
            frontCamera = CameraIrohSender.isFrontCamera(),
        )
    }
}

/** Groups camera + session + codec for cleaner lifecycle management. */
data class StreamingSession(
    val camera: CameraDevice,
    val captureSession: CameraCaptureSession,
    val codec: MediaCodec,
)

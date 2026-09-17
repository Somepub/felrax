package ee.felrax.android

import android.hardware.camera2.CameraDevice
import android.hardware.camera2.CameraCaptureSession
import android.media.MediaCodec

enum class StreamMode { RTP_UDP, IROH }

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
            fps = CameraSender.getTargetFps(),
            bitrate = CameraSender.getTargetBitrate(),
            width = CameraSender.getTargetWidth(),
            height = CameraSender.getTargetHeight(),
            iFrameInterval = CameraSender.getIFrameInterval(),
            frontCamera = CameraSender.isFrontCamera(),
        )
    }
}

data class StreamingSession(
    val camera: CameraDevice,
    val captureSession: CameraCaptureSession,
    val codec: MediaCodec,
)

package ee.felrax.android

object CameraJni {
    // Implemented in crate/core/src/camera/android.rs
    external fun onCameraFrame(streamUid: String, jpegData: ByteArray, width: Int, height: Int)
}

package ee.felrax.android

import android.app.Application

class FelraxApp : Application() {

    override fun onCreate() {
        super.onCreate()
        try {
            System.loadLibrary("felrax_android")
        } catch (t: Throwable) {}

        try {
            Class.forName("ee.felrax.android.HardwareDecoder")
            CameraSender.storeDecoderClass(HardwareDecoder::class.java)
        } catch (_: Exception) {}
    }
}

package ee.felrax.android

import android.app.Application

class FelraxApp : Application() {

    external fun initRustlsPlatformVerifier(context: android.content.Context)

    override fun onCreate() {
        super.onCreate()
        try {
            System.loadLibrary("felrax_android")
            initRustlsPlatformVerifier(this)
        } catch (t: Throwable) {
            // ignore - initialization best-effort
        }
    }

    companion object {
        init { /* no-op, native lib loaded above in onCreate */ }
    }
}
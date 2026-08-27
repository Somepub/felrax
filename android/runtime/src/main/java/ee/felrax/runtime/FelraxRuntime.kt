package ee.felrax.runtime

import android.app.Activity
import android.content.Intent
import android.os.Handler
import android.os.Looper
import android.net.Uri
import androidx.core.content.ContextCompat
import ee.felrax.android.FelraxRuntimeActivity
import ee.felrax.android.PluginNative
import java.util.concurrent.atomic.AtomicBoolean

object FelraxRuntime {
    private val launching = AtomicBoolean(false)

    @JvmStatic
    fun configureNetwork(context: android.content.Context, address: String?) {
        if (address.isNullOrBlank()) return
        val uri = Uri.parse(if ("://" in address) address else "grpc://$address")
        val host = uri.host ?: return
        val port = if (uri.port > 0) uri.port else 50051
        context.applicationContext
            .getSharedPreferences("felrax.runtime", android.content.Context.MODE_PRIVATE)
            .edit()
            .putString("network.host", host)
            .putInt("network.port", port)
            .apply()
    }

    @JvmStatic
    fun ensureStarted(activity: Activity, keepAlive: FelraxKeepAlive = FelraxKeepAlive.FELRAX) {
        if (keepAlive == FelraxKeepAlive.FELRAX) {
            ContextCompat.startForegroundService(
                activity,
                Intent(activity, FelraxRuntimeService::class.java),
            )
        } else {
            activity.stopService(Intent(activity, FelraxRuntimeService::class.java))
        }
        if (runCatching(PluginNative::isReady).getOrDefault(false)) return
        if (!launching.compareAndSet(false, true)) return

        val returnIntent = Intent(activity, activity::class.java)
            .addFlags(Intent.FLAG_ACTIVITY_REORDER_TO_FRONT or Intent.FLAG_ACTIVITY_NO_ANIMATION)
        activity.startActivity(
            Intent(activity, FelraxRuntimeActivity::class.java)
                .addFlags(Intent.FLAG_ACTIVITY_NO_ANIMATION),
        )
        Handler(Looper.getMainLooper()).postDelayed({
            activity.startActivity(returnIntent)
            launching.set(false)
        }, RUNTIME_START_DELAY_MS)
    }

    private const val RUNTIME_START_DELAY_MS = 500L
}

enum class FelraxKeepAlive {
    FELRAX,
    HOST_APP,
}

package ee.felrax.android

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.os.Handler
import android.os.Looper
import android.os.Process
import android.util.Log

class FelraxRecoveryReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent?) {
        if (intent?.action != ACTION_RECOVER_NATIVE_UI) return

        val pending = goAsync()
        val appContext = context.applicationContext
        if (!FelraxUiLifecycle.beginRelaunch()) {
            pending.finish()
            return
        }
        Thread {
            try {
                val stalePid = intent.getIntExtra(EXTRA_STALE_PID, -1)
                    .takeIf { it > 0 && it != Process.myPid() }
                    ?: FelraxUiLifecycle.read(appContext)?.pid
                if (
                    stalePid != null &&
                    !FelraxUiLifecycle.retireProcess(appContext, stalePid)
                ) {
                    Log.e(TAG, "Unable to retire stale native UI process pid=$stalePid")
                    FelraxUiLifecycle.endRelaunch()
                    pending.finish()
                    return@Thread
                }
                stalePid?.let { FelraxUiLifecycle.clear(appContext, it) }
                Handler(Looper.getMainLooper()).post {
                    try {
                        appContext.startActivity(
                            Intent(appContext, FelraxActivity::class.java).addFlags(
                                Intent.FLAG_ACTIVITY_NEW_TASK or
                                    Intent.FLAG_ACTIVITY_CLEAR_TOP or
                                    Intent.FLAG_ACTIVITY_SINGLE_TOP,
                            ),
                        )
                    } catch (error: Throwable) {
                        Log.e(TAG, "Unable to launch Felrax UI", error)
                    } finally {
                        FelraxUiLifecycle.endRelaunch()
                        pending.finish()
                    }
                }
            } catch (error: Throwable) {
                Log.e(TAG, "Unable to recover native Felrax UI", error)
                FelraxUiLifecycle.endRelaunch()
                pending.finish()
            }
        }.apply {
            name = "felrax-ui-recovery"
            start()
        }
    }

    companion object {
        const val ACTION_RECOVER_NATIVE_UI = "ee.felrax.android.action.RECOVER_NATIVE_UI"
        const val EXTRA_STALE_PID = "ee.felrax.android.extra.STALE_PID"
        private const val TAG = "felrax_launcher"
    }
}

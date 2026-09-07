package ee.felrax.android

import android.app.ActivityManager
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.os.Handler
import android.os.Looper
import android.os.Process
import android.os.SystemClock
import android.util.Log

class FelraxRecoveryReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent?) {
        if (intent?.action != ACTION_RECOVER_NATIVE_UI) return

        val pending = goAsync()
        val appContext = context.applicationContext
        Thread {
            try {
                retireStaleUiProcess(appContext)
                Handler(Looper.getMainLooper()).post {
                    try {
                        appContext.startActivity(
                            Intent(appContext, FelraxActivity::class.java).addFlags(
                                Intent.FLAG_ACTIVITY_NEW_TASK or
                                    Intent.FLAG_ACTIVITY_CLEAR_TASK or
                                    Intent.FLAG_ACTIVITY_SINGLE_TOP,
                            ),
                        )
                    } catch (error: Throwable) {
                        Log.e(TAG, "Unable to launch Felrax UI", error)
                    } finally {
                        pending.finish()
                    }
                }
            } catch (error: Throwable) {
                Log.e(TAG, "Unable to recover native Felrax UI", error)
                pending.finish()
            }
        }.apply {
            name = "felrax-ui-recovery"
            start()
        }
    }

    private fun retireStaleUiProcess(context: Context) {
        val manager = context.getSystemService(Context.ACTIVITY_SERVICE) as ActivityManager
        val stalePid = manager.runningAppProcesses
            ?.firstOrNull { it.processName == context.packageName }
            ?.pid
            ?.takeIf { it != Process.myPid() }
            ?: return

        Log.w(TAG, "Retiring stale Felrax UI process pid=$stalePid")
        Process.killProcess(stalePid)
        val deadline = SystemClock.uptimeMillis() + PROCESS_EXIT_TIMEOUT_MS
        while (
            SystemClock.uptimeMillis() < deadline &&
            java.io.File("/proc/$stalePid").exists()
        ) {
            SystemClock.sleep(PROCESS_EXIT_POLL_MS)
        }
    }

    companion object {
        const val ACTION_RECOVER_NATIVE_UI = "ee.felrax.android.action.RECOVER_NATIVE_UI"
        private const val TAG = "felrax_launcher"
        private const val PROCESS_EXIT_TIMEOUT_MS = 5_000L
        private const val PROCESS_EXIT_POLL_MS = 25L
    }
}

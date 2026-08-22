package ee.felrax.android

import android.app.Activity
import android.app.ActivityManager
import android.content.Context
import android.content.Intent
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.os.Process
import android.os.SystemClock
import android.util.Log

class FelraxRestartActivity : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val manager = getSystemService(Context.ACTIVITY_SERVICE) as ActivityManager
        val forceRestart = intent.getBooleanExtra(EXTRA_FORCE_RESTART, false)
        val existing = manager.appTasks.firstOrNull { task ->
            val info = task.taskInfo
            !forceRestart &&
                (info.baseActivity?.className == FelraxActivity::class.java.name ||
                    info.topActivity?.className == FelraxActivity::class.java.name)
        }
        if (existing != null) {
            Log.i(TAG, "Bringing the existing Felrax UI to the foreground")
            existing.moveToFront()
            finish()
            return
        }

        val stalePid = manager.runningAppProcesses
            ?.firstOrNull { it.processName == packageName }
            ?.pid
            ?.takeIf { it != Process.myPid() }

        Thread {
            if (stalePid != null) {
                Log.w(TAG, "Retiring stale Felrax process pid=$stalePid")
                Process.killProcess(stalePid)
                val deadline = SystemClock.uptimeMillis() + PROCESS_EXIT_TIMEOUT_MS
                while (
                    SystemClock.uptimeMillis() < deadline &&
                    java.io.File("/proc/$stalePid").exists()
                ) {
                    SystemClock.sleep(PROCESS_EXIT_POLL_MS)
                }
            }

            Handler(Looper.getMainLooper()).post {
                try {
                    startActivity(
                        Intent(this, FelraxActivity::class.java).addFlags(
                            Intent.FLAG_ACTIVITY_NEW_TASK or
                                Intent.FLAG_ACTIVITY_CLEAR_TASK or
                                Intent.FLAG_ACTIVITY_SINGLE_TOP,
                        ),
                    )
                } catch (error: Throwable) {
                    Log.e(TAG, "Unable to launch Felrax UI", error)
                } finally {
                    finish()
                }
            }
        }.start()
    }

    companion object {
        const val EXTRA_FORCE_RESTART = "ee.felrax.android.extra.FORCE_RESTART"
        private const val TAG = "felrax_launcher"
        private const val PROCESS_EXIT_TIMEOUT_MS = 1_500L
        private const val PROCESS_EXIT_POLL_MS = 25L
    }
}

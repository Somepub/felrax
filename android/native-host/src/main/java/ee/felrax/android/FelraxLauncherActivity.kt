package ee.felrax.android

import android.app.Activity
import android.content.Context
import android.content.Intent
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.os.Process
import android.util.Log

class FelraxLauncherActivity : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)

        val manager = getSystemService(Context.ACTIVITY_SERVICE) as android.app.ActivityManager
        val reportedUiProcessPid = manager.runningAppProcesses
            ?.firstOrNull { process ->
                process.processName == packageName && process.pid != Process.myPid()
            }
            ?.pid
        val lifecycle = FelraxUiLifecycle.read(this)
        val uiProcessPid = reportedUiProcessPid ?: lifecycle?.pid?.takeIf { pid ->
            FelraxUiLifecycle.isFelraxProcess(this, pid)
        }
        val existingTask = manager.appTasks.firstOrNull { task ->
            val info = task.taskInfo ?: return@firstOrNull false
            info.baseActivity?.className == FelraxActivity::class.java.name ||
                    info.topActivity?.className == FelraxActivity::class.java.name
        }

        if (
            existingTask != null &&
            uiProcessPid != null &&
            lifecycle?.pid == uiProcessPid &&
            lifecycle.phase == FelraxUiLifecycle.Phase.RUNNING
        ) {
            Log.i(TAG, "Bringing the existing Felrax UI to the foreground")
            existingTask.moveToFront()
            finish()
            return
        }

        if (
            uiProcessPid != null &&
            lifecycle?.pid == uiProcessPid &&
            lifecycle.phase == FelraxUiLifecycle.Phase.STARTING
        ) {
            Log.i(TAG, "Felrax native UI is already starting pid=$uiProcessPid")
            existingTask?.moveToFront()
            finish()
            return
        }

        if (
            uiProcessPid != null &&
            lifecycle?.pid == uiProcessPid &&
            lifecycle.phase == FelraxUiLifecycle.Phase.DETACHED
        ) {
            Log.i(TAG, "Reattaching Felrax UI to the retained runtime process")
            try {
                startActivity(
                    Intent(this, FelraxActivity::class.java).addFlags(
                        Intent.FLAG_ACTIVITY_NEW_TASK or
                            Intent.FLAG_ACTIVITY_CLEAR_TOP or
                            Intent.FLAG_ACTIVITY_SINGLE_TOP,
                    ),
                )
            } catch (error: Throwable) {
                Log.e(TAG, "Unable to reattach Felrax UI", error)
            } finally {
                finish()
            }
            return
        }

        if (!FelraxUiLifecycle.beginRelaunch()) {
            Log.i(TAG, "Native UI launch is already in progress")
            finish()
            return
        }

        Thread {
            val stalePid = uiProcessPid
            if (stalePid != null && !FelraxUiLifecycle.retireProcess(this, stalePid)) {
                Log.e(TAG, "Stale native UI process did not exit pid=$stalePid")
                FelraxUiLifecycle.endRelaunch()
                finishOnMainThread()
                return@Thread
            }
            FelraxUiLifecycle.clear(this, lifecycle?.pid)
            Handler(Looper.getMainLooper()).post {
                try {
                    startActivity(
                        Intent(this, FelraxActivity::class.java).addFlags(
                            Intent.FLAG_ACTIVITY_NEW_TASK or
                                    Intent.FLAG_ACTIVITY_CLEAR_TOP or
                                    Intent.FLAG_ACTIVITY_SINGLE_TOP,
                        ),
                    )
                } catch (error: Throwable) {
                    Log.e(TAG, "Unable to launch Felrax UI", error)
                } finally {
                    FelraxUiLifecycle.endRelaunch()
                    finish()
                }
            }
        }.apply {
            name = "felrax-ui-launcher"
            start()
        }
    }

    private fun finishOnMainThread() {
        Handler(Looper.getMainLooper()).post { finish() }
    }

    companion object {
        private const val TAG = "felrax_launcher"
    }
}

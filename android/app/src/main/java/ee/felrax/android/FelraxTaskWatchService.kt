package ee.felrax.android

import android.app.Service
import android.content.Intent
import android.os.IBinder
import android.os.Process
import android.util.Log

/**
 * Watches task removal from a process that NativeActivity cannot block.
 *
 * winit supports one event loop per process. Some Android builds time out the
 * main NativeActivity during a recent-apps dismissal and retain that unusable
 * process because the location service is still active. Resetting the main
 * process here guarantees that the next launcher tap starts a fresh event loop.
 */
class FelraxTaskWatchService : Service() {
    private var mainPid = -1

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        intent?.getIntExtra(EXTRA_MAIN_PID, -1)?.takeIf { it > 0 }?.let {
            mainPid = it
        }
        return START_NOT_STICKY
    }

    override fun onTaskRemoved(rootIntent: Intent?) {
        Log.i(TAG, "Felrax task removed; resetting main pid=$mainPid")
        val pid = mainPid
        stopSelf()
        if (pid > 0 && pid != Process.myPid()) {
            Process.killProcess(pid)
        }
        super.onTaskRemoved(rootIntent)
    }

    override fun onBind(intent: Intent?): IBinder? = null

    companion object {
        const val EXTRA_MAIN_PID = "ee.felrax.android.extra.MAIN_PID"
        private const val TAG = "felrax_task_watch"
    }
}

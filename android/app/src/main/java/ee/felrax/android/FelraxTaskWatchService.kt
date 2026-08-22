package ee.felrax.android

import android.app.Service
import android.content.Intent
import android.os.IBinder
import android.os.Process
import android.util.Log

class FelraxTaskWatchService : Service() {
    private var mainPid = -1

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        intent?.getIntExtra(EXTRA_MAIN_PID, -1)?.takeIf { it > 0 }?.let {
            mainPid = it
        }
        return START_NOT_STICKY
    }

    override fun onTaskRemoved(rootIntent: Intent?) {
        val pid = mainPid
        Log.i(TAG, "Felrax task removed; retiring UI process pid=$pid")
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

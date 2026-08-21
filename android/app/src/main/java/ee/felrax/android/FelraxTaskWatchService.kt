package ee.felrax.android

import android.app.Service
import android.content.Intent
import android.os.IBinder
import android.util.Log

/**
 * Compatibility shell for older installs. Task removal must not kill Felrax:
 * the foreground service is expected to continue when its UI card is dismissed.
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
        Log.i(TAG, "Felrax task removed; foreground runtime remains active")
        stopSelf()
        super.onTaskRemoved(rootIntent)
    }

    override fun onBind(intent: Intent?): IBinder? = null

    companion object {
        const val EXTRA_MAIN_PID = "ee.felrax.android.extra.MAIN_PID"
        private const val TAG = "felrax_task_watch"
    }
}

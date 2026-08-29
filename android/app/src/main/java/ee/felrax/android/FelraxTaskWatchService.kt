package ee.felrax.android

import android.app.Service
import android.content.Intent
import android.os.IBinder
import android.util.Log

class FelraxTaskWatchService : Service() {
    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        return START_STICKY
    }

    override fun onTaskRemoved(rootIntent: Intent?) {
        Log.i(TAG, "Felrax task removed; retaining background runtime")
        super.onTaskRemoved(rootIntent)
    }

    override fun onBind(intent: Intent?): IBinder? = null

    private companion object { const val TAG = "felrax_task_watch" }
}

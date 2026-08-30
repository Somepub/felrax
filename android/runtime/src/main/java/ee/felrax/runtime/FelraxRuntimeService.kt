package ee.felrax.runtime

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import android.os.PowerManager
import android.util.Log
import androidx.core.app.NotificationCompat

class FelraxRuntimeService : Service() {
    private var runtime: FelraxRuntimeHandle? = null
    private var wakeLock: PowerManager.WakeLock? = null
    private var killProcessOnExit = false

    override fun onCreate() {
        super.onCreate()
        ensureNotificationChannel()
        acquireWakeLock()
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (intent?.hasExtra(EXTRA_KILL_PROCESS) == true) {
            killProcessOnExit = intent.getBooleanExtra(EXTRA_KILL_PROCESS, false)
        }
        if (intent?.action == ACTION_EXIT) {
            requestExit()
            return START_NOT_STICKY
        }

        return try {
            startForegroundCompat(buildNotification())
            val endpoint = intent?.getStringExtra(EXTRA_SERVER_URL)
                ?.takeIf(String::isNotBlank)
            val config = endpoint?.let { FelraxConfig(FelraxRestTransport(it)) } ?: FelraxConfig()
            runtime = FelraxRuntime.start(applicationContext, config)
            runtime?.startLocation()
            Log.i(TAG, "Felrax runtime service started startId=$startId")
            START_REDELIVER_INTENT
        } catch (error: Throwable) {
            Log.e(TAG, "Unable to start Felrax runtime service", error)
            stopSelf()
            START_NOT_STICKY
        }
    }

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onDestroy() {
        stopRuntime()
        releaseWakeLock()
        runCatching { stopForeground(STOP_FOREGROUND_REMOVE) }
        super.onDestroy()
    }

    private fun stopRuntime() {
        runCatching { runtime?.stopLocation() }
            .onFailure { Log.w(TAG, "Unable to stop location", it) }
        runtime = null
        FelraxRuntime.stop()
    }

    private fun requestExit() {
        stopRuntime()
        runCatching { ee.felrax.android.PluginDiscovery.shutdown(applicationContext) }
            .onFailure { Log.w(TAG, "Unable to stop plugin discovery", it) }
        stopSelf()
        if (killProcessOnExit) {
            android.os.Handler(mainLooper).postDelayed(
                { android.os.Process.killProcess(android.os.Process.myPid()) },
                150L,
            )
        }
    }

    private fun startForegroundCompat(notification: Notification) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            startForeground(
                NOTIFICATION_ID,
                notification,
                ServiceInfo.FOREGROUND_SERVICE_TYPE_LOCATION,
            )
        } else {
            startForeground(NOTIFICATION_ID, notification)
        }
    }

    private fun buildNotification(): Notification {
        val launchIntent = packageManager.getLaunchIntentForPackage(packageName)
            ?: Intent(Intent.ACTION_MAIN).apply {
                addCategory(Intent.CATEGORY_LAUNCHER)
                `package` = packageName
            }
        val contentIntent = PendingIntent.getActivity(
            this,
            0,
            launchIntent.addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
        val exitIntent = PendingIntent.getService(
            this,
            1,
            Intent(this, FelraxRuntimeService::class.java).setAction(ACTION_EXIT),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
        return NotificationCompat.Builder(this, CHANNEL_ID)
            .setSmallIcon(android.R.drawable.presence_online)
            .setContentTitle("Felrax")
            .setContentText("Runtime active")
            .setContentIntent(contentIntent)
            .setCategory(NotificationCompat.CATEGORY_SERVICE)
            .setOnlyAlertOnce(true)
            .setOngoing(true)
            .addAction(0, "Exit", exitIntent)
            .build()
    }

    private fun acquireWakeLock() {
        if (wakeLock?.isHeld == true) return
        wakeLock = runCatching {
            (getSystemService(Context.POWER_SERVICE) as PowerManager)
                .newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "$packageName:felrax-runtime")
                .apply {
                    setReferenceCounted(false)
                    acquire()
                }
        }.onFailure { Log.w(TAG, "Unable to acquire runtime wake lock", it) }.getOrNull()
    }

    private fun releaseWakeLock() {
        runCatching { wakeLock?.takeIf(PowerManager.WakeLock::isHeld)?.release() }
            .onFailure { Log.w(TAG, "Unable to release runtime wake lock", it) }
        wakeLock = null
    }

    private fun ensureNotificationChannel() {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.O) return
        val manager = getSystemService(NotificationManager::class.java)
        if (manager.getNotificationChannel(CHANNEL_ID) == null) {
            manager.createNotificationChannel(
                NotificationChannel(
                    CHANNEL_ID,
                    "Felrax runtime",
                    NotificationManager.IMPORTANCE_LOW,
                ),
            )
        }
    }

    companion object {
        const val ACTION_EXIT = "ee.felrax.runtime.action.EXIT"
        const val EXTRA_SERVER_URL = "felrax.serverUrl"
        const val EXTRA_KILL_PROCESS = "felrax.killProcessOnExit"
        private const val TAG = "felrax_runtime_service"
        private const val CHANNEL_ID = "felrax_runtime"
        private const val NOTIFICATION_ID = 20_001
    }
}

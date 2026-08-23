package ee.felrax.android

import android.Manifest
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.app.ActivityManager
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import android.os.PowerManager
import android.util.Log
import androidx.core.app.NotificationCompat
import androidx.core.content.ContextCompat

class FelraxLocationService : Service() {
    private var wakeLock: PowerManager.WakeLock? = null

    private companion object {
        const val NOTIF_CHANNEL_ID = "felrax_location"
        const val NOTIF_ID = 20001
        const val TAG = "felrax_service"
        const val ACTION_EXIT = "ee.felrax.android.action.EXIT"
    }

    override fun onCreate() {
        super.onCreate()
        ensureNotificationChannel()
        acquireRuntimeWakeLock()
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (intent?.action == ACTION_EXIT) {
            exitFelrax()
            return START_NOT_STICKY
        }

        try {
            val notification = buildNotification()
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                startForeground(
                    NOTIF_ID,
                    notification,
                    ServiceInfo.FOREGROUND_SERVICE_TYPE_LOCATION,
                )
            } else {
                startForeground(NOTIF_ID, notification)
            }
        } catch (t: Throwable) {
            Log.e(TAG, "startForeground failed: ${t.message}", t)
            stopSelf()
            return START_NOT_STICKY
        }

        val hasFine = ContextCompat.checkSelfPermission(this, Manifest.permission.ACCESS_FINE_LOCATION) == PackageManager.PERMISSION_GRANTED
        val hasCoarse = ContextCompat.checkSelfPermission(this, Manifest.permission.ACCESS_COARSE_LOCATION) == PackageManager.PERMISSION_GRANTED
        if (!hasFine && !hasCoarse) {
            Log.e(TAG, "missing location permission, stopping")
            stopSelf()
            return START_NOT_STICKY
        }

        try {
            LocationProvider.startFromContext(applicationContext)
        } catch (t: Throwable) {
            Log.e(TAG, "LocationProvider.startFromContext failed: ${t.message}", t)
        }

        Log.i(TAG, "onStartCommand startId=$startId intent=$intent")
        return START_STICKY
    }

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onDestroy() {
        try {
            LocationProvider.stop()
        } catch (t: Throwable) {
            Log.w(TAG, "LocationProvider.stop failed: ${t.message}", t)
        }
        try {
            stopForeground(STOP_FOREGROUND_REMOVE)
        } catch (t: Throwable) {
            Log.w(TAG, "stopForeground failed: ${t.message}", t)
        }
        releaseRuntimeWakeLock()
        super.onDestroy()
    }

    private fun buildNotification(): Notification {
        val baseLaunchIntent = packageManager.getLaunchIntentForPackage(packageName) ?: Intent(Intent.ACTION_MAIN).apply {
            addCategory(Intent.CATEGORY_LAUNCHER)
            `package` = packageName
        }

        val contentIntent = PendingIntent.getActivity(
            this,
            0,
            baseLaunchIntent.addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
        )

        val exitIntent = PendingIntent.getService(
            this,
            1,
            Intent(this, FelraxLocationService::class.java).setAction(ACTION_EXIT),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
        )

        return NotificationCompat.Builder(this, NOTIF_CHANNEL_ID)
            .setSmallIcon(R.mipmap.ic_launcher_foreground)
            .setContentTitle("Felrax")
            .setContentText("Felrax running…")
            .setContentIntent(contentIntent)
            .setCategory(NotificationCompat.CATEGORY_SERVICE)
            .setOnlyAlertOnce(true)
            .setOngoing(true)
            .addAction(0, "Exit", exitIntent)
            .build()
    }

    private fun exitFelrax() {
        Log.i(TAG, "Explicit exit requested")

        try {
            PluginDiscovery.shutdown(applicationContext)
        } catch (t: Throwable) {
            Log.w(TAG, "Plugin shutdown failed: ${t.message}", t)
        }

        try {
            stopService(Intent(this, FelraxTaskWatchService::class.java))
        } catch (t: Throwable) {
            Log.w(TAG, "Task watchdog stop failed: ${t.message}", t)
        }

        try {
            packageManager.setComponentEnabledSetting(
                ComponentName(this, ee.felrax.android.ipc.FelraxBusService::class.java),
                PackageManager.COMPONENT_ENABLED_STATE_DISABLED,
                PackageManager.DONT_KILL_APP,
            )
        } catch (t: Throwable) {
            Log.w(TAG, "Bus service disable failed: ${t.message}", t)
        }

        try {
            stopService(Intent(this, ee.felrax.android.ipc.FelraxBusService::class.java))
        } catch (t: Throwable) {
            Log.w(TAG, "Bus service stop failed: ${t.message}", t)
        }

        try {
            val activityManager = getSystemService(Context.ACTIVITY_SERVICE) as ActivityManager
            activityManager.appTasks.forEach { it.finishAndRemoveTask() }
        } catch (t: Throwable) {
            Log.w(TAG, "Task removal failed: ${t.message}", t)
        }

        try {
            LocationProvider.stop()
            stopForeground(STOP_FOREGROUND_REMOVE)
            stopSelf()
        } finally {
            // A full exit intentionally resets Rust process-wide state. Delay
            // briefly so Android can remove the task and notification first.
            Thread {
                Thread.sleep(150L)
                android.os.Process.killProcess(android.os.Process.myPid())
            }.start()
        }
    }

    private fun acquireRuntimeWakeLock() {
        if (wakeLock?.isHeld == true) {
            return
        }

        try {
            wakeLock =
                (getSystemService(Context.POWER_SERVICE) as PowerManager)
                    .newWakeLock(
                        PowerManager.PARTIAL_WAKE_LOCK,
                        "$packageName:background-runtime",
                    )
                    .apply {
                        setReferenceCounted(false)
                        acquire()
                    }
            Log.i(TAG, "Background runtime wake lock acquired")
        } catch (t: Throwable) {
            wakeLock = null
            Log.e(TAG, "Unable to acquire background runtime wake lock: ${t.message}", t)
        }
    }

    private fun releaseRuntimeWakeLock() {
        try {
            wakeLock?.takeIf { it.isHeld }?.release()
            Log.i(TAG, "Background runtime wake lock released")
        } catch (t: Throwable) {
            Log.w(TAG, "Unable to release background runtime wake lock: ${t.message}", t)
        } finally {
            wakeLock = null
        }
    }

    private fun ensureNotificationChannel() {
        val nm = getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
        val existing = nm.getNotificationChannel(NOTIF_CHANNEL_ID)
        if (existing == null) {
            val channel = NotificationChannel(
                NOTIF_CHANNEL_ID,
                "Felrax location",
                NotificationManager.IMPORTANCE_DEFAULT
            )
            nm.createNotificationChannel(channel)
        }
    }
}

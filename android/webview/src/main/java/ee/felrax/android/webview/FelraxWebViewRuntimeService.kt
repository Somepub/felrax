package ee.felrax.android.webview

import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import android.os.PowerManager
import androidx.core.app.NotificationCompat
import ee.felrax.android.LocationProvider
import ee.felrax.runtime.FelraxConfig
import ee.felrax.runtime.FelraxRestTransport
import ee.felrax.runtime.FelraxRuntime

class FelraxWebViewRuntimeService : Service() {
    private var wakeLock: PowerManager.WakeLock? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val endpoint = intent?.getStringExtra(EXTRA_SERVER_URL)
            ?.takeIf(String::isNotBlank)
            ?: ee.felrax.webview.FelraxWebView.DEFAULT_SERVER_URL
        ensureChannel()
        val notification = NotificationCompat.Builder(this, CHANNEL_ID)
            .setSmallIcon(android.R.drawable.presence_online)
            .setContentTitle("Felrax WebView")
            .setContentText("Network runtime active")
            .setCategory(NotificationCompat.CATEGORY_SERVICE)
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .build()
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            startForeground(NOTIFICATION_ID, notification, ServiceInfo.FOREGROUND_SERVICE_TYPE_LOCATION)
        } else {
            startForeground(NOTIFICATION_ID, notification)
        }
        acquireWakeLock()
        FelraxRuntime.start(applicationContext, FelraxConfig(FelraxRestTransport(endpoint)))
        LocationProvider.startFromContext(applicationContext)
        return START_STICKY
    }

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onDestroy() {
        LocationProvider.stop()
        wakeLock?.takeIf { it.isHeld }?.release()
        wakeLock = null
        stopForeground(STOP_FOREGROUND_REMOVE)
        super.onDestroy()
    }

    private fun acquireWakeLock() {
        if (wakeLock?.isHeld == true) return
        wakeLock = (getSystemService(Context.POWER_SERVICE) as PowerManager)
            .newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "$packageName:webview-runtime")
            .apply {
                setReferenceCounted(false)
                acquire()
            }
    }

    private fun ensureChannel() {
        val notifications = getSystemService(NotificationManager::class.java)
        if (notifications.getNotificationChannel(CHANNEL_ID) == null) {
            notifications.createNotificationChannel(
                NotificationChannel(CHANNEL_ID, "Felrax WebView runtime", NotificationManager.IMPORTANCE_LOW),
            )
        }
    }

    companion object {
        const val EXTRA_SERVER_URL = "felrax.serverUrl"
        private const val CHANNEL_ID = "felrax_webview_runtime"
        private const val NOTIFICATION_ID = 20_002
    }
}

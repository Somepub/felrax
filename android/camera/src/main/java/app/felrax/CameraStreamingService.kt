package app.felrax

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.Service
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.os.IBinder
import android.util.Log
import android.widget.Toast
import java.util.concurrent.Executors

class CameraStreamingService : Service() {
    private val mainHandler = Handler(Looper.getMainLooper())
    private val cameraExecutor = Executors.newSingleThreadExecutor { task ->
        Thread(task, "felrax-camera-service")
    }

    override fun onCreate() {
        super.onCreate()
        createNotificationChannel()
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        when (intent?.action) {
            ACTION_STOP -> {
                cameraExecutor.execute {
                    CameraSender.stop()
                    mainHandler.post {
                        stopForeground(STOP_FOREGROUND_REMOVE)
                        stopSelfResult(startId)
                    }
                }
            }
            ACTION_START -> {
                try {
                    val notification = buildNotification()
                    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                        startForeground(
                            NOTIFICATION_ID,
                            notification,
                            ServiceInfo.FOREGROUND_SERVICE_TYPE_CAMERA,
                        )
                    } else {
                        startForeground(NOTIFICATION_ID, notification)
                    }
                } catch (error: SecurityException) {
                    Log.e(TAG, "Camera foreground service permission is missing", error)
                    stopForeground(STOP_FOREGROUND_REMOVE)
                    stopSelfResult(startId)
                    return START_NOT_STICKY
                } catch (error: IllegalStateException) {
                    Log.e(TAG, "Camera foreground service start is not allowed", error)
                    stopSelfResult(startId)
                    return START_NOT_STICKY
                }

                val mode = intent.getStringExtra(EXTRA_MODE)
                    ?.let { runCatching { CameraSender.Mode.valueOf(it) }.getOrNull() }
                if (mode == null) {
                    Log.e(TAG, "Camera service received an invalid stream mode")
                    stopForeground(STOP_FOREGROUND_REMOVE)
                    stopSelfResult(startId)
                    return START_NOT_STICKY
                }

                val uid = intent.getStringExtra(EXTRA_UID).orEmpty()
                val multicastGroup = intent.getStringExtra(EXTRA_MULTICAST_GROUP).orEmpty()
                val port = intent.getIntExtra(EXTRA_PORT, DEFAULT_RTP_PORT)
                cameraExecutor.execute {
                    try {
                        CameraSender.start(applicationContext, mode, uid, multicastGroup, port)
                    } catch (error: Exception) {
                        Log.e(TAG, "Camera stream startup failed", error)
                        CameraSender.stop()
                        mainHandler.post {
                            Toast.makeText(
                                applicationContext,
                                error.message ?: "Unable to start camera streaming",
                                Toast.LENGTH_LONG,
                            ).show()
                            stopForeground(STOP_FOREGROUND_REMOVE)
                            stopSelfResult(startId)
                        }
                    }
                }
            }
            else -> stopSelfResult(startId)
        }
        return START_NOT_STICKY
    }

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onDestroy() {
        CameraSender.stop()
        cameraExecutor.shutdownNow()
        super.onDestroy()
    }

    private fun createNotificationChannel() {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.O) return
        val channel = NotificationChannel(
            CHANNEL_ID,
            "Camera streaming",
            NotificationManager.IMPORTANCE_LOW,
        )
        getSystemService(NotificationManager::class.java)?.createNotificationChannel(channel)
    }

    private fun buildNotification(): Notification {
        val builder = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            Notification.Builder(this, CHANNEL_ID)
        } else {
            @Suppress("DEPRECATION")
            Notification.Builder(this)
        }
        return builder
            .setSmallIcon(android.R.drawable.presence_video_online)
            .setContentTitle("Felrax camera streaming")
            .setContentText("Camera stream is active")
            .setOngoing(true)
            .build()
    }

    companion object {
        const val ACTION_START = "app.felrax.camera.START"
        const val ACTION_STOP = "app.felrax.camera.STOP"
        const val EXTRA_MODE = "mode"
        const val EXTRA_UID = "uid"
        const val EXTRA_MULTICAST_GROUP = "multicast_group"
        const val EXTRA_PORT = "port"
        private const val TAG = "felrax-camera-service"
        private const val CHANNEL_ID = "felrax_camera_stream"
        private const val NOTIFICATION_ID = 43
        private const val DEFAULT_RTP_PORT = 5004
    }
}

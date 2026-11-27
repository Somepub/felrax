package ee.felrax.runtime

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.app.ActivityManager
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.content.pm.ServiceInfo
import android.net.ConnectivityManager
import android.net.Network
import android.os.Build
import android.os.Binder
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.os.PowerManager
import android.util.Log
import org.json.JSONObject
import androidx.core.app.NotificationCompat
import app.felrax.ipc.IFelraxRuntime
import app.felrax.ipc.IFelraxRuntimeEventCallback
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicInteger
import java.util.concurrent.atomic.AtomicLong

class FelraxRuntimeService : Service() {
    @Volatile private var runtime: FelraxRuntimeHandle? = null
    @Volatile private var killProcessOnExit = false
    @Volatile private var lastEndpoint: String? = null
    @Volatile private var lastGroupProtocol = FelraxGroupProtocol.STATIC_GROUP_KEY
    @Volatile private var groupProtocolConfigured = false
    private val runtimeExecutor = Executors.newSingleThreadExecutor { runnable ->
        Thread(runnable, "felrax-runtime-lifecycle").apply { isDaemon = true }
    }
    private val runtimeStartQueued = AtomicBoolean(false)
    private val runtimeStartRetryScheduled = AtomicBoolean(false)
    private val runtimeStartFailures = AtomicInteger(0)
    private val serviceDestroyed = AtomicBoolean(false)
    private val exitRequested = AtomicBoolean(false)
    private val lifecycleHandler = Handler(Looper.getMainLooper())
    private var runtimeWakeLock: PowerManager.WakeLock? = null
    private val wakeLockRenewal = object : Runnable {
        override fun run() {
            val wakeLock = runtimeWakeLock
            if (wakeLock != null) {
                runCatching { wakeLock.acquire(WAKE_LOCK_TIMEOUT_MS) }
                    .onFailure { Log.w(TAG, "Unable to renew runtime wake lock", it) }
                lifecycleHandler.postDelayed(this, WAKE_LOCK_RENEW_INTERVAL_MS)
            }
        }
    }
    private val backgroundFallback = Runnable {
        if (visibleUiLeases.isEmpty()) {
            if (FelraxNative.isReady()) startNotificationPump()
            enqueueRuntimeStart()
        }
    }
    private val runtimeHealthCheck = object : Runnable {
        override fun run() {
            if (serviceDestroyed.get() || exitRequested.get()) return
            startNotificationPump()
            val current = runtime
            if (current != null && !runCatching { current.isRunning }.getOrDefault(false)) {
                Log.e(TAG, "Felrax runtime stopped unexpectedly; scheduling a restart")
                runtime = null
                scheduleRuntimeStartRetry()
            }
            lifecycleHandler.postDelayed(this, RUNTIME_HEALTH_INTERVAL_MS)
        }
    }
    private val subscriptions = ConcurrentHashMap<IBinder, RuntimeSubscription>()
    private val uiLeases = ConcurrentHashMap<IBinder, IBinder.DeathRecipient>()
    private val visibleUiLeases = ConcurrentHashMap<IBinder, Boolean>()
    private val runtimeGeneration = AtomicLong(0L)
    private val notificationActive = AtomicBoolean(false)
    private val notificationPermissionMissing = AtomicBoolean(false)
    private var notificationThread: Thread? = null
    private val networkMonitorLock = Any()
    @Volatile private var defaultNetwork: Network? = null
    private var defaultNetworkCallback: ConnectivityManager.NetworkCallback? = null

    private val runtimeBinder = object : IFelraxRuntime.Stub() {
        override fun protocolVersion(): Int = 1

        override fun isReady(): Boolean = FelraxNative.isReady()

        override fun attachUi(token: IBinder) {
            if (!callerHasHostSignature()) return
            lifecycleHandler.removeCallbacks(backgroundFallback)
            uiLeases.remove(token)?.let { runCatching { token.unlinkToDeath(it, 0) } }
            visibleUiLeases[token] = true
            updateLocationVisibility()
            val lease = IBinder.DeathRecipient {
                uiLeases.remove(token)
                visibleUiLeases.remove(token)
                updateLocationVisibility()
                Log.i(TAG, "Native UI lease ended")
                scheduleBackgroundFallback()
            }
            try {
                token.linkToDeath(lease, 0)
                uiLeases[token] = lease
                Log.d(TAG, "Native UI lease attached")
            } catch (error: Throwable) {
                Log.w(TAG, "Unable to attach native UI lease", error)
            }
        }

        override fun detachUi(token: IBinder) {
            if (!callerHasHostSignature()) return
            uiLeases.remove(token)?.let { runCatching { token.unlinkToDeath(it, 0) } }
            visibleUiLeases.remove(token)
            updateLocationVisibility()
            Log.d(TAG, "Native UI lease detached")
            if (uiLeases.isEmpty()) scheduleBackgroundFallback()
        }

        override fun setUiVisible(token: IBinder, visible: Boolean) {
            if (!callerHasHostSignature() || !uiLeases.containsKey(token)) return
            if (visible) {
                visibleUiLeases[token] = true
                lifecycleHandler.removeCallbacks(backgroundFallback)
            } else {
                visibleUiLeases.remove(token)
                if (visibleUiLeases.isEmpty()) scheduleBackgroundFallback()
            }
            updateLocationVisibility()
        }

        override fun registerTrustedWebUi(pluginId: String): Boolean {
            if (!callerHasHostSignature() || !FelraxNative.isReady()) return false
            return FelraxNative.registerTrustedWebUi(pluginId)
        }

        override fun sendRequest(busHandle: Long, request: ByteArray): ByteArray {
            if (!callerHasHostSignature() || !FelraxNative.isReady()) return ByteArray(0)
            return FelraxNative.pluginRequest(busHandle, request)
        }

        override fun pluginDisconnected(pluginId: String) {
            if (!callerHasHostSignature()) return
            FelraxNative.pluginDisconnected(pluginId)
        }

        override fun subscribeEvents(
            busHandle: Long,
            sessionId: Long,
            callback: IFelraxRuntimeEventCallback,
        ) {
            if (!callerHasHostSignature()) return
            val key = callback.asBinder()
            subscriptions.remove(key)?.close()
            RuntimeSubscription(busHandle, sessionId, runtimeGeneration.get(), callback).also {
                subscriptions[key] = it
                it.start()
            }
        }

        override fun unsubscribeEvents(
            busHandle: Long,
            sessionId: Long,
            callback: IFelraxRuntimeEventCallback,
        ) {
            subscriptions.remove(callback.asBinder())?.close()
        }
    }

    override fun onCreate() {
        super.onCreate()
        monitorDefaultNetwork()
        ensureNotificationChannel()
        restoreRuntimeConfiguration()
        logPreviousProcessExit()
        acquireRuntimeWakeLock()
        lifecycleHandler.postDelayed(runtimeHealthCheck, RUNTIME_HEALTH_INTERVAL_MS)
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (serviceDestroyed.get()) return START_NOT_STICKY
        val backgroundLocationGranted = Build.VERSION.SDK_INT < Build.VERSION_CODES.Q ||
            checkSelfPermission(android.Manifest.permission.ACCESS_BACKGROUND_LOCATION) ==
            PackageManager.PERMISSION_GRANTED
        if (intent == null && !backgroundLocationGranted) {
            Log.e(
                TAG,
                "Android restarted the runtime service without ACCESS_BACKGROUND_LOCATION; background location restart may be blocked",
            )
        }
        if (intent?.hasExtra(EXTRA_KILL_PROCESS) == true) {
            killProcessOnExit = intent.getBooleanExtra(EXTRA_KILL_PROCESS, false)
        }
        if (intent?.action == ACTION_EXIT) {
            Log.i(TAG, "Felrax exit notification action received")
            runCatching { startForegroundCompat(buildNotification()) }
            requestExit()
            return START_NOT_STICKY
        }
        if (exitRequested.get()) return START_NOT_STICKY

        if (intent?.action == ACTION_VOICE_STARTED) {
            if (checkSelfPermission(android.Manifest.permission.RECORD_AUDIO) !=
                PackageManager.PERMISSION_GRANTED
            ) {
                Log.e(TAG, "Cannot enable voice foreground mode without microphone permission")
                return START_NOT_STICKY
            }
            return try {
                startForegroundCompat(buildNotification(microphone = true), microphone = true)
                startNotificationPump()
                START_STICKY
            } catch (error: Throwable) {
                Log.e(TAG, "Unable to enable microphone foreground mode", error)
                START_NOT_STICKY
            }
        }
        if (intent?.action == ACTION_VOICE_STOPPED) {
            return try {
                startForegroundCompat(buildNotification())
                START_STICKY
            } catch (error: Throwable) {
                Log.e(TAG, "Unable to disable microphone foreground mode", error)
                START_NOT_STICKY
            }
        }

        return try {
            startForegroundCompat(buildNotification())
            startNotificationPump()
            if (intent?.hasExtra(EXTRA_SERVER_URL) == true) {
                lastEndpoint = intent.getStringExtra(EXTRA_SERVER_URL)
                    ?.takeIf(String::isNotBlank)
            }
            intent?.getStringExtra(EXTRA_GROUP_PROTOCOL)
                ?.let(::parseGroupProtocol)
                ?.let {
                    lastGroupProtocol = it
                    groupProtocolConfigured = true
                }
            if (!groupProtocolConfigured && intent?.hasExtra(EXTRA_UI_ATTACHED) == true) {
                lastGroupProtocol = FelraxGroupProtocol.STATIC_GROUP_KEY
                groupProtocolConfigured = true
            }
            persistRuntimeConfiguration()
            if (intent?.getBooleanExtra(EXTRA_UI_ATTACHED, false) == true) {
                scheduleBackgroundFallback()
            } else {
                enqueueRuntimeStart()
            }
            if (intent == null) {
                Log.w(TAG, "Felrax runtime service recreated by Android; starting from saved configuration")
                enqueueRuntimeStart()
            }
            Log.i(TAG, "Felrax runtime service started startId=$startId systemRestart=${intent == null}")
            START_STICKY
        } catch (error: Throwable) {
            Log.e(TAG, "Unable to start Felrax runtime service", error)
            stopSelf()
            START_NOT_STICKY
        }
    }

    override fun onBind(intent: Intent?): IBinder = runtimeBinder

    override fun onTaskRemoved(rootIntent: Intent?) {
        Log.i(TAG, "Felrax task removed; keeping runtime owner")
        super.onTaskRemoved(rootIntent)
    }

    override fun onDestroy() {
        serviceDestroyed.set(true)
        stopMonitoringDefaultNetwork()
        LocationProvider.setForegroundActive(false)
        lifecycleHandler.removeCallbacks(backgroundFallback)
        lifecycleHandler.removeCallbacks(runtimeStartRetry)
        lifecycleHandler.removeCallbacks(runtimeHealthCheck)
        uiLeases.forEach { (token, recipient) ->
            runCatching { token.unlinkToDeath(recipient, 0) }
        }
        uiLeases.clear()
        visibleUiLeases.clear()
        subscriptions.values.toList().forEach(RuntimeSubscription::close)
        subscriptions.clear()
        stopRuntime()
        runtimeExecutor.shutdownNow()
        releaseRuntimeWakeLock()
        runCatching { stopForeground(STOP_FOREGROUND_REMOVE) }
        super.onDestroy()
    }

    private fun monitorDefaultNetwork() {
        val manager = getSystemService(Context.CONNECTIVITY_SERVICE) as? ConnectivityManager
        if (manager == null) {
            Log.w(TAG, "ConnectivityManager unavailable; Iroh network handovers will not be signalled")
            return
        }

        val callback = object : ConnectivityManager.NetworkCallback() {
            override fun onAvailable(network: Network) {
                val changed = synchronized(networkMonitorLock) {
                    if (defaultNetwork == network) {
                        false
                    } else {
                        defaultNetwork = network
                        true
                    }
                }
                if (changed) {
                    Log.i(TAG, "Default network changed; notifying Iroh endpoints")
                    runCatching { FelraxNative.notifyNetworkChanged() }
                        .onFailure { Log.e(TAG, "Unable to notify Iroh about network change", it) }
                }
            }

            override fun onLost(network: Network) {
                synchronized(networkMonitorLock) {
                    if (defaultNetwork == network) defaultNetwork = null
                }
            }
        }

        try {
            manager.registerDefaultNetworkCallback(callback)
            defaultNetworkCallback = callback
        } catch (error: RuntimeException) {
            Log.e(TAG, "Unable to monitor default network changes", error)
        }
    }

    private fun stopMonitoringDefaultNetwork() {
        val callback = defaultNetworkCallback ?: return
        defaultNetworkCallback = null
        val manager = getSystemService(Context.CONNECTIVITY_SERVICE) as? ConnectivityManager
        runCatching { manager?.unregisterNetworkCallback(callback) }
            .onFailure { Log.w(TAG, "Unable to stop default network monitor", it) }
    }

    private fun callerHasHostSignature(): Boolean =
        packageManager.checkSignatures(applicationInfo.uid, Binder.getCallingUid()) ==
            PackageManager.SIGNATURE_MATCH

    private fun updateLocationVisibility() {
        LocationProvider.setForegroundActive(visibleUiLeases.isNotEmpty())
    }

    private fun scheduleBackgroundFallback() {
        lifecycleHandler.removeCallbacks(backgroundFallback)
        lifecycleHandler.postDelayed(backgroundFallback, UI_ATTACH_TIMEOUT_MS)
    }

    private fun enqueueRuntimeStart() {
        lifecycleHandler.removeCallbacks(runtimeStartRetry)
        runtimeStartRetryScheduled.set(false)
        if (serviceDestroyed.get() || !runtimeStartQueued.compareAndSet(false, true)) return
        runtimeExecutor.execute {
            try {
                startRuntimeIfNeeded()
            } finally {
                runtimeStartQueued.set(false)
            }
        }
    }

    private fun startRuntimeIfNeeded() {
        if (serviceDestroyed.get()) return
        val running = runtime?.let { handle ->
            runCatching { FelraxNative.isReady() }.getOrDefault(false) && handle.isRunning
        } == true
        if (running) {
            runtimeStartFailures.set(0)
            startNotificationPump()
            return
        }
        runtime = null
        runCatching {
            val config = lastEndpoint?.let {
                FelraxConfig(
                    FelraxRestTransport(
                        it,
                        cacheFile = replayCacheFile(lastGroupProtocol),
                    ),
                    defaultProtocol = lastGroupProtocol,
                )
            }
                ?: FelraxConfig(defaultProtocol = lastGroupProtocol)
            val handle = FelraxRuntime.start(applicationContext, config)
            runtime = handle
            handle.startLocation()
            startNotificationPump()
            runtimeStartFailures.set(0)
            lifecycleHandler.removeCallbacks(runtimeStartRetry)
            runtimeStartRetryScheduled.set(false)
            Log.i(TAG, "Background Felrax runtime attached")
        }.onFailure { error ->
            runtime = null
            runCatching { FelraxRuntime.stop() }
                .onFailure { stopError -> Log.w(TAG, "Unable to reset failed Felrax runtime start", stopError) }
            Log.e(TAG, "Unable to start background Felrax runtime", error)
            scheduleRuntimeStartRetry()
        }
    }

    private val runtimeStartRetry = Runnable {
        runtimeStartRetryScheduled.set(false)
        enqueueRuntimeStart()
    }

    private fun scheduleRuntimeStartRetry() {
        if (serviceDestroyed.get() || exitRequested.get()) return
        if (!runtimeStartRetryScheduled.compareAndSet(false, true)) return
        val attempt = runtimeStartFailures.getAndIncrement().coerceAtMost(RETRY_DELAYS_MS.lastIndex)
        val delayMs = RETRY_DELAYS_MS[attempt]
        Log.w(TAG, "Scheduling Felrax runtime start retry attempt=${attempt + 1} delayMs=$delayMs")
        lifecycleHandler.postDelayed(runtimeStartRetry, delayMs)
    }

    private fun restoreRuntimeConfiguration() {
        val preferences = getSharedPreferences(PREFERENCES_NAME, Context.MODE_PRIVATE)
        lastEndpoint = preferences.getString(KEY_SERVER_URL, null)
        lastGroupProtocol = parseGroupProtocol(
            preferences.getString(KEY_GROUP_PROTOCOL, null).orEmpty(),
        ) ?: FelraxGroupProtocol.STATIC_GROUP_KEY
        groupProtocolConfigured = preferences.getBoolean(KEY_GROUP_PROTOCOL_CONFIGURED, false)
    }

    private fun persistRuntimeConfiguration() {
        val preferences = getSharedPreferences(PREFERENCES_NAME, Context.MODE_PRIVATE)
        val editor = preferences.edit()
            .putString(KEY_GROUP_PROTOCOL, lastGroupProtocol.storageNamespace)
            .putBoolean(KEY_GROUP_PROTOCOL_CONFIGURED, groupProtocolConfigured)
        if (lastEndpoint == null) {
            editor.remove(KEY_SERVER_URL)
        } else {
            editor.putString(KEY_SERVER_URL, lastEndpoint)
        }
        if (!editor.commit()) {
            Log.e(TAG, "Unable to persist Felrax runtime configuration")
        }
    }

    private fun logPreviousProcessExit() {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R) return
        val manager = getSystemService(Context.ACTIVITY_SERVICE) as? ActivityManager ?: return
        val previousExit = runCatching {
            manager.getHistoricalProcessExitReasons(packageName, 0, 8)
                .firstOrNull { it.processName == packageName }
        }.onFailure { Log.w(TAG, "Unable to read previous Felrax process exit", it) }
            .getOrNull() ?: return
        Log.w(
            TAG,
            "Previous Felrax process exit timestamp=${previousExit.timestamp} reason=${previousExit.reason} status=${previousExit.status} description=${previousExit.description} pss=${previousExit.pss} rss=${previousExit.rss}",
        )
    }

    private inner class RuntimeSubscription(
        private val busHandle: Long,
        private val sessionId: Long,
        private val generation: Long,
        private val callback: IFelraxRuntimeEventCallback,
    ) : IBinder.DeathRecipient, AutoCloseable {
        private val active = AtomicBoolean(true)
        private val callbackBinder = callback.asBinder()
        private val thread = Thread(::pump, "felrax-runtime-events-$sessionId").apply {
            isDaemon = true
        }

        fun start() {
            try {
                callbackBinder.linkToDeath(this, 0)
                thread.start()
            } catch (_: Throwable) {
                close()
            }
        }

        private fun pump() {
            while (active.get() && runtimeGeneration.get() == generation) {
                try {
                    if (!FelraxNative.isReady()) {
                        Thread.sleep(100)
                        continue
                    }
                    val event = FelraxNative.waitPluginEvent(busHandle, sessionId, 30_000)
                        ?: continue
                    if (active.get() && runtimeGeneration.get() == generation) {
                        callback.onRuntimeEvent(sessionId, event)
                    }
                } catch (_: InterruptedException) {
                    Thread.currentThread().interrupt()
                    break
                } catch (_: Throwable) {
                    break
                }
            }
            close()
        }

        override fun binderDied() = close()

        override fun close() {
            if (!active.compareAndSet(true, false)) return
            subscriptions.remove(callbackBinder, this)
            runCatching { callbackBinder.unlinkToDeath(this, 0) }
            thread.interrupt()
        }
    }

    private fun stopRuntime() {
        runtimeGeneration.incrementAndGet()
        val current = runtime
        runtime = null
        runCatching { current?.stopLocation() }
            .onFailure { Log.w(TAG, "Unable to stop location", it) }
        stopNotificationPump()
        FelraxRuntime.stop()
    }

    private fun requestExit() {
        if (!exitRequested.compareAndSet(false, true)) return
        val terminateProcess = killProcessOnExit
        if (terminateProcess) {
            finishAppTasks()
        }
        Log.i(TAG, "Runtime shutdown queued pid=${android.os.Process.myPid()}")
        runtimeExecutor.execute {
            Log.i(TAG, "Runtime shutdown starting pid=${android.os.Process.myPid()}")
            stopRuntime()
            runCatching { PluginDiscovery.shutdown(applicationContext) }
                .onFailure { Log.w(TAG, "Unable to stop plugin discovery", it) }
            Log.i(TAG, "Runtime shutdown complete pid=${android.os.Process.myPid()}")
            lifecycleHandler.post {
                stopSelf()
                if (terminateProcess) {
                    android.os.Handler(mainLooper).postDelayed(
                        { android.os.Process.killProcess(android.os.Process.myPid()) },
                        150L,
                    )
                }
            }
        }
    }

    private fun finishAppTasks() {
        val tasks = runCatching {
            (getSystemService(Context.ACTIVITY_SERVICE) as? ActivityManager)?.appTasks.orEmpty()
        }.getOrElse { error ->
            Log.e(TAG, "Unable to get Felrax app tasks for exit", error)
            return
        }

        tasks.forEach { task ->
            runCatching { task.finishAndRemoveTask() }
                .onFailure { error -> Log.e(TAG, "Unable to close Felrax app task", error) }
        }
        Log.i(TAG, "Closed Felrax app tasks count=${tasks.size}")
    }

    private fun startForegroundCompat(notification: Notification, microphone: Boolean = false) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            val serviceTypes = if (microphone && Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                ServiceInfo.FOREGROUND_SERVICE_TYPE_LOCATION or
                    ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE
            } else {
                ServiceInfo.FOREGROUND_SERVICE_TYPE_LOCATION
            }
            startForeground(
                NOTIFICATION_ID,
                notification,
                serviceTypes,
            )
        } else {
            startForeground(NOTIFICATION_ID, notification)
        }
    }

    private fun buildNotification(microphone: Boolean = false): Notification {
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
            Intent(this, FelraxRuntimeService::class.java)
                .setAction(ACTION_EXIT)
                .putExtra(EXTRA_KILL_PROCESS, true),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
        return NotificationCompat.Builder(this, CHANNEL_ID)
            .setSmallIcon(applicationInfo.icon.takeIf { it != 0 } ?: R.drawable.felrax_icon)
            .setContentTitle("Felrax")
            .setContentText(if (microphone) "Voice active — microphone in use" else "Runtime active")
            .setContentIntent(contentIntent)
            .setCategory(NotificationCompat.CATEGORY_SERVICE)
            .setOnlyAlertOnce(true)
            .setOngoing(true)
            .addAction(0, "Exit", exitIntent)
            .build()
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
        if (manager.getNotificationChannel(EVENT_CHANNEL_ID) == null) {
            manager.createNotificationChannel(
                NotificationChannel(
                    EVENT_CHANNEL_ID,
                    "Felrax messages",
                    NotificationManager.IMPORTANCE_HIGH,
                ).apply {
                    description = "Incoming Felrax messages and group activity"
                    enableVibration(true)
                },
            )
        }
    }

    private fun startNotificationPump() {
        if (!hasEventNotificationPermission()) {
            if (notificationPermissionMissing.compareAndSet(false, true)) {
                Log.i(TAG, "Waiting for Android notification permission before starting event delivery")
            }
            return
        }
        notificationPermissionMissing.set(false)
        if (!notificationActive.compareAndSet(false, true)) return
        notificationThread = Thread({
            Log.i(TAG, "Android notification pump started")
            while (notificationActive.get()) {
                try {
                    val payload = FelraxNative.waitNotification(30_000L) ?: continue
                    postEventNotification(JSONObject(payload.toString(Charsets.UTF_8)))
                } catch (_: InterruptedException) {
                    Thread.currentThread().interrupt()
                    break
                } catch (error: Throwable) {
                    if (notificationActive.get()) Log.w(TAG, "Notification pump failed", error)
                }
            }
        }, "felrax-notifications").apply {
            isDaemon = true
            start()
        }
    }

    private fun stopNotificationPump() {
        notificationActive.set(false)
        notificationThread?.interrupt()
        notificationThread = null
    }

    private fun acquireRuntimeWakeLock() {
        if (runtimeWakeLock?.isHeld == true) return
        runtimeWakeLock = runCatching {
            (getSystemService(Context.POWER_SERVICE) as? PowerManager)
                ?.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "$packageName:felrax-runtime")
                ?.apply {
                    setReferenceCounted(false)
                    acquire(WAKE_LOCK_TIMEOUT_MS)
                }
        }.onFailure { Log.w(TAG, "Unable to acquire runtime wake lock", it) }.getOrNull()
        if (runtimeWakeLock != null) {
            Log.i(TAG, "Runtime partial wake lock active")
            lifecycleHandler.removeCallbacks(wakeLockRenewal)
            lifecycleHandler.postDelayed(wakeLockRenewal, WAKE_LOCK_RENEW_INTERVAL_MS)
        }
    }

    private fun releaseRuntimeWakeLock() {
        lifecycleHandler.removeCallbacks(wakeLockRenewal)
        runCatching { runtimeWakeLock?.takeIf(PowerManager.WakeLock::isHeld)?.release() }
            .onFailure { Log.w(TAG, "Unable to release runtime wake lock", it) }
        runtimeWakeLock = null
    }

    private fun postEventNotification(event: JSONObject) {
        if (visibleUiLeases.isNotEmpty()) {
            Log.d(
                TAG,
                "Suppressing Android event notification while Felrax is visible kind=${event.optString("kind")}",
            )
            return
        }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
            checkSelfPermission(android.Manifest.permission.POST_NOTIFICATIONS) !=
            PackageManager.PERMISSION_GRANTED
        ) {
            Log.w(TAG, "Dropping Android event notification because POST_NOTIFICATIONS is denied")
            return
        }
        val id = event.optString("id").ifBlank { "felrax-event" }
        val launchIntent = packageManager.getLaunchIntentForPackage(packageName)
            ?: Intent(Intent.ACTION_MAIN).apply {
                addCategory(Intent.CATEGORY_LAUNCHER)
                `package` = packageName
            }
        val contentIntent = PendingIntent.getActivity(
            this,
            id.hashCode(),
            launchIntent.addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
        val notification = NotificationCompat.Builder(this, EVENT_CHANNEL_ID)
            .setSmallIcon(applicationInfo.icon.takeIf { it != 0 } ?: R.drawable.felrax_icon)
            .setContentTitle(event.optString("title", "Felrax"))
            .setContentText(event.optString("body"))
            .setStyle(NotificationCompat.BigTextStyle().bigText(event.optString("body")))
            .setContentIntent(contentIntent)
            .setAutoCancel(true)
            .setPriority(NotificationCompat.PRIORITY_HIGH)
            .setDefaults(NotificationCompat.DEFAULT_ALL)
            .setCategory(
                when (event.optString("kind")) {
                    "videoStream" -> NotificationCompat.CATEGORY_EVENT
                    "groupInvite", "groupChange" -> NotificationCompat.CATEGORY_SOCIAL
                    else -> NotificationCompat.CATEGORY_MESSAGE
                },
            )
            .build()
        getSystemService(NotificationManager::class.java).notify(id.hashCode(), notification)
        Log.i(
            TAG,
            "Posted Android event notification kind=${event.optString("kind")} title=${event.optString("title")}",
        )
    }

    private fun replayCacheFile(protocol: FelraxGroupProtocol): java.io.File =
        applicationContext.filesDir.resolve("protocols")
            .resolve(protocol.storageNamespace)
            .resolve("rest-replay.pb")

    private fun parseGroupProtocol(value: String): FelraxGroupProtocol? = when (
        value.trim().lowercase()
    ) {
        "static", "static-group-key", "staticgroupkey" ->
            FelraxGroupProtocol.STATIC_GROUP_KEY
        "transport", "transport-only", "transportonly" ->
            FelraxGroupProtocol.TRANSPORT_ONLY
        else -> null
    }

    private fun hasEventNotificationPermission(): Boolean =
        Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU ||
            checkSelfPermission(android.Manifest.permission.POST_NOTIFICATIONS) ==
            PackageManager.PERMISSION_GRANTED

    companion object {
        const val ACTION_EXIT = "ee.felrax.runtime.action.EXIT"
        const val ACTION_VOICE_STARTED = "ee.felrax.runtime.action.VOICE_STARTED"
        const val ACTION_VOICE_STOPPED = "ee.felrax.runtime.action.VOICE_STOPPED"
        const val EXTRA_SERVER_URL = "felrax.serverUrl"
        const val EXTRA_GROUP_PROTOCOL = "felrax.groupProtocol"
        const val EXTRA_KILL_PROCESS = "felrax.killProcessOnExit"
        const val EXTRA_UI_ATTACHED = "felrax.uiAttached"
        private const val UI_ATTACH_TIMEOUT_MS = 5_000L
        private const val TAG = "felrax_runtime_service"
        private const val CHANNEL_ID = "felrax_runtime"
        private const val EVENT_CHANNEL_ID = "felrax_events_v2"
        private const val NOTIFICATION_ID = 20_001
        private const val RUNTIME_HEALTH_INTERVAL_MS = 5_000L
        private const val PREFERENCES_NAME = "felrax_runtime"
        private const val KEY_SERVER_URL = "server_url"
        private const val KEY_GROUP_PROTOCOL = "group_protocol"
        private const val KEY_GROUP_PROTOCOL_CONFIGURED = "group_protocol_configured"
        private val RETRY_DELAYS_MS = longArrayOf(5_000L, 15_000L, 30_000L, 60_000L)
        private const val WAKE_LOCK_TIMEOUT_MS = 10L * 60L * 1000L
        private const val WAKE_LOCK_RENEW_INTERVAL_MS = 5L * 60L * 1000L
    }
}

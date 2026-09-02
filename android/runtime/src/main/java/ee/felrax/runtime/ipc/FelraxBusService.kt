package ee.felrax.runtime.ipc

import android.app.Service
import android.content.ComponentName
import android.content.Intent
import android.content.ServiceConnection
import android.content.pm.PackageManager
import android.os.Binder
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.os.SystemClock
import android.util.Log
import ee.felrax.runtime.FelraxNative
import ee.felrax.android.ipc.IFelraxBus
import ee.felrax.android.ipc.IFelraxPluginEventCallback
import ee.felrax.android.ipc.IFelraxRuntime
import ee.felrax.android.ipc.IFelraxRuntimeEventCallback
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicBoolean

class FelraxBusService : Service() {
    private val subscriptions = ConcurrentHashMap<IBinder, EventSubscription>()
    @Volatile private var remoteRuntime: IFelraxRuntime? = null
    private var remoteBound = false
    private val reconnectHandler = Handler(Looper.getMainLooper())
    private val reconnect = Runnable { bindRuntime() }

    private val runtimeConnection = object : ServiceConnection {
        override fun onServiceConnected(name: ComponentName, service: IBinder) {
            remoteRuntime = IFelraxRuntime.Stub.asInterface(service)
            subscriptions.values.forEach(EventSubscription::remoteConnectionChanged)
            Log.d(TAG, "Runtime gateway connected")
        }

        override fun onServiceDisconnected(name: ComponentName) {
            remoteRuntime = null
            subscriptions.values.forEach(EventSubscription::remoteConnectionChanged)
            scheduleRuntimeBind()
        }

        override fun onBindingDied(name: ComponentName) {
            remoteRuntime = null
            subscriptions.values.forEach(EventSubscription::remoteConnectionChanged)
            releaseRuntimeBinding()
            scheduleRuntimeBind()
        }

        override fun onNullBinding(name: ComponentName) {
            remoteRuntime = null
            subscriptions.values.forEach(EventSubscription::remoteConnectionChanged)
            releaseRuntimeBinding()
            scheduleRuntimeBind()
        }
    }

    private val binder = object : IFelraxBus.Stub() {
        override fun registerTrustedWebUi(busHandle: Long, pluginId: String): Boolean {
            if (!callerHasHostSignature()) return false
            if (FelraxNative.isReady()) return FelraxNative.registerTrustedWebUi(pluginId)
            return remoteRuntime?.let { remote ->
                runCatching { remote.registerTrustedWebUi(pluginId) }.getOrDefault(false)
            } ?: false
        }

        override fun sendPluginRequest(busHandle: Long, request: ByteArray): ByteArray {
            val deadline = SystemClock.uptimeMillis() + RUNTIME_REQUEST_WAIT_MS
            while (SystemClock.uptimeMillis() < deadline) {
                if (FelraxNative.isReady()) return FelraxNative.pluginRequest(busHandle, request)
                val remote = remoteRuntime
                if (remote != null) {
                    val response = runCatching { remote.sendRequest(busHandle, request) }.getOrNull()
                    if (response != null && response.isNotEmpty()) return response
                }
                SystemClock.sleep(RUNTIME_REQUEST_POLL_MS)
            }
            return "{\"ok\":false,\"error\":{\"code\":\"runtimeUnavailable\",\"message\":\"Felrax runtime is still starting\"}}"
                .toByteArray(Charsets.UTF_8)
        }

        override fun subscribePluginEvents(
            busHandle: Long,
            sessionId: Long,
            callback: IFelraxPluginEventCallback
        ) {
            val key = callback.asBinder()
            subscriptions.remove(key)?.close()
            EventSubscription(busHandle, sessionId, callback, remoteRuntime).also {
                subscriptions[key] = it
                it.start()
            }
        }

        override fun unsubscribePluginEvents(callback: IFelraxPluginEventCallback) {
            subscriptions.remove(callback.asBinder())?.close()
        }
    }

    private fun callerHasHostSignature(): Boolean =
        packageManager.checkSignatures(applicationInfo.uid, Binder.getCallingUid()) ==
            PackageManager.SIGNATURE_MATCH

    override fun onCreate() {
        super.onCreate()
        bindRuntime()
    }

    override fun onBind(intent: Intent): IBinder = binder

    override fun onDestroy() {
        reconnectHandler.removeCallbacks(reconnect)
        releaseRuntimeBinding()
        subscriptions.values.toList().forEach(EventSubscription::close)
        subscriptions.clear()
        super.onDestroy()
    }

    private fun bindRuntime() {
        if (remoteBound) return
        val intent = Intent("ee.felrax.runtime.BIND_RUNTIME").setComponent(
            ComponentName(this, "ee.felrax.runtime.FelraxRuntimeService"),
        )
        remoteBound = runCatching {
            bindService(intent, runtimeConnection, BIND_AUTO_CREATE)
        }.getOrDefault(false)
        if (!remoteBound) scheduleRuntimeBind()
    }

    private fun scheduleRuntimeBind() {
        reconnectHandler.removeCallbacks(reconnect)
        reconnectHandler.postDelayed(reconnect, 1_000L)
    }

    private fun releaseRuntimeBinding() {
        if (!remoteBound) return
        runCatching { unbindService(runtimeConnection) }
        remoteBound = false
        remoteRuntime = null
    }

    private inner class EventSubscription(
        private val busHandle: Long,
        private val sessionId: Long,
        private val callback: IFelraxPluginEventCallback,
        private val initialRemote: IFelraxRuntime?,
    ) : IBinder.DeathRecipient, AutoCloseable {
        private val active = AtomicBoolean(true)
        private val remoteMode = initialRemote != null
        private val remoteSubscribed = AtomicBoolean(false)
        private val callbackBinder = callback.asBinder()
        private val remoteCallback = object : IFelraxRuntimeEventCallback.Stub() {
            override fun onRuntimeEvent(id: Long, event: ByteArray) {
                if (id == sessionId && active.get()) callback.onPluginEvent(event)
            }
        }
        private val thread = Thread(::pump, "felrax-plugin-push-$sessionId").apply {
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

        fun remoteConnectionChanged() {
            remoteSubscribed.set(false)
        }

        private fun pump() {
            while (active.get()) {
                try {
                    val remote = initialRemote ?: remoteRuntime
                    if (remoteMode) {
                        val current = remoteRuntime
                        if (current != null && remoteSubscribed.compareAndSet(false, true)) {
                            current.subscribeEvents(busHandle, sessionId, remoteCallback)
                        }
                        Thread.sleep(100)
                        continue
                    }
                    if (remote != null) {
                        if (remoteSubscribed.compareAndSet(false, true)) {
                            remote.subscribeEvents(busHandle, sessionId, remoteCallback)
                        }
                        Thread.sleep(100)
                        continue
                    }
                    if (!FelraxNative.isReady()) {
                        Thread.sleep(100)
                        continue
                    }
                    val event = FelraxNative.waitPluginEvent(busHandle, sessionId, 30_000)
                        ?: continue
                    callback.onPluginEvent(event)
                } catch (_: InterruptedException) {
                    Thread.currentThread().interrupt()
                    break
                } catch (_: Throwable) {
                    break
                }
            }
            close()
        }

        override fun binderDied() {
            close()
        }

        override fun close() {
            if (!active.compareAndSet(true, false)) return
            subscriptions.remove(callbackBinder, this)
            try {
                callbackBinder.unlinkToDeath(this, 0)
            } catch (_: Throwable) {
            }
            if (remoteSubscribed.get()) remoteRuntime?.let { runtime ->
                runCatching { runtime.unsubscribeEvents(busHandle, sessionId, remoteCallback) }
            }
            thread.interrupt()
        }
    }

    private companion object {
        const val TAG = "felrax_bus_service"
        const val RUNTIME_REQUEST_WAIT_MS = 2_000L
        const val RUNTIME_REQUEST_POLL_MS = 50L
    }
}

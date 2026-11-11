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
import org.json.JSONObject
import ee.felrax.runtime.FelraxNative
import ee.felrax.runtime.PluginDiscovery
import ee.felrax.android.ipc.IFelraxBus
import ee.felrax.android.ipc.IFelraxPluginEventCallback
import ee.felrax.android.ipc.IFelraxRuntime
import ee.felrax.android.ipc.IFelraxRuntimeEventCallback
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicBoolean

class FelraxBusService : Service() {
    private val subscriptions = ConcurrentHashMap<IBinder, EventSubscription>()
    private val sessionOwners = ConcurrentHashMap<Long, SessionOwner>()
    private val pluginSessions = ConcurrentHashMap<String, Long>()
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
            val callerUid = Binder.getCallingUid()
            val requestJson = runCatching {
                JSONObject(request.toString(Charsets.UTF_8))
            }.getOrNull() ?: return requestError("invalidRequest", "request must be valid JSON")
            val connecting = requestJson.optString("type") == "connect"
            val requestedPluginId = requestJson.optString("pluginId").takeIf { connecting }
            if (connecting) {
                if (requestedPluginId.isNullOrBlank() || !callerOwnsPlugin(requestedPluginId, callerUid)) {
                    return requestError("callerUnauthorized", "caller does not own this plugin ID")
                }
            } else {
                val sessionId = requestJson.optLong("sessionId", -1L)
                if (sessionOwners[sessionId]?.uid != callerUid) {
                    return requestError("sessionUnauthorized", "plugin session belongs to another caller")
                }
            }
            val deadline = SystemClock.uptimeMillis() + RUNTIME_REQUEST_WAIT_MS
            while (SystemClock.uptimeMillis() < deadline) {
                val response = if (FelraxNative.isReady()) {
                    FelraxNative.pluginRequest(busHandle, request)
                } else {
                    val remote = remoteRuntime
                    if (remote == null) {
                        SystemClock.sleep(RUNTIME_REQUEST_POLL_MS)
                        continue
                    }
                    runCatching { remote.sendRequest(busHandle, request) }.getOrNull()
                }
                if (response == null) {
                    SystemClock.sleep(RUNTIME_REQUEST_POLL_MS)
                    continue
                }
                if (response.isNotEmpty()) {
                    if (connecting) {
                        val result = runCatching { JSONObject(response.toString(Charsets.UTF_8)) }.getOrNull()
                        val sessionId = result?.optLong("sessionId", 0L) ?: 0L
                        if (result?.optBoolean("ok") == true && sessionId != 0L) {
                            val pluginId = requestedPluginId!!
                            pluginSessions.put(pluginId, sessionId)?.let(sessionOwners::remove)
                            sessionOwners[sessionId] = SessionOwner(callerUid, pluginId)
                        }
                    }
                    return response
                }
                SystemClock.sleep(RUNTIME_REQUEST_POLL_MS)
            }
            return requestError("runtimeUnavailable", "Felrax runtime is still starting")
        }

        override fun subscribePluginEvents(
            busHandle: Long,
            sessionId: Long,
            callback: IFelraxPluginEventCallback
        ) {
            val callerUid = Binder.getCallingUid()
            if (sessionOwners[sessionId]?.uid != callerUid) return
            val key = callback.asBinder()
            subscriptions.remove(key)?.close()
            EventSubscription(busHandle, sessionId, callback, FelraxNative.isReady()).also {
                subscriptions[key] = it
                it.start()
            }
        }

        override fun unsubscribePluginEvents(callback: IFelraxPluginEventCallback) {
            val subscription = subscriptions[callback.asBinder()] ?: return
            if (subscription.ownerUid != Binder.getCallingUid()) return
            subscriptions.remove(callback.asBinder())?.close()
        }
    }

    private fun callerHasHostSignature(): Boolean =
        packageManager.checkSignatures(applicationInfo.uid, Binder.getCallingUid()) ==
            PackageManager.SIGNATURE_MATCH

    private fun callerOwnsPlugin(pluginId: String, callerUid: Int): Boolean {
        if (callerUid == applicationInfo.uid) return callerHasHostSignature()
        val plugin = PluginDiscovery.discover(this).firstOrNull { it.id == pluginId } ?: return false
        val pluginUid = runCatching {
            packageManager.getApplicationInfo(plugin.packageName, 0).uid
        }.getOrNull()
        return pluginUid == callerUid
    }

    private fun requestError(code: String, message: String): ByteArray =
        JSONObject()
            .put("requestId", "")
            .put("ok", false)
            .put("error", JSONObject().put("code", code).put("message", message))
            .toString()
            .toByteArray(Charsets.UTF_8)

    private data class SessionOwner(val uid: Int, val pluginId: String)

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
        private val localMode: Boolean,
    ) : IBinder.DeathRecipient, AutoCloseable {
        val ownerUid: Int = Binder.getCallingUid()
        private val active = AtomicBoolean(true)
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
                Log.d(
                    TAG,
                    "Plugin event subscription session=$sessionId endpoint=${if (localMode) "local" else "remote"}",
                )
                thread.start()
            } catch (_: Throwable) {
                close()
            }
        }

        fun remoteConnectionChanged() {
            if (!localMode) remoteSubscribed.set(false)
        }

        private fun pump() {
            while (active.get()) {
                try {
                    if (!localMode) {
                        val remote = remoteRuntime
                        if (remoteSubscribed.compareAndSet(false, true)) {
                            if (remote != null) {
                                remote.subscribeEvents(busHandle, sessionId, remoteCallback)
                            } else {
                                remoteSubscribed.set(false)
                            }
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

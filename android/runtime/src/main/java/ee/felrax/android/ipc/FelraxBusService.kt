package ee.felrax.android.ipc

import android.app.Service
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Binder
import android.os.IBinder
import ee.felrax.android.PluginNative
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicBoolean

class FelraxBusService : Service() {
    private val subscriptions = ConcurrentHashMap<IBinder, EventSubscription>()

    private val binder = object : IFelraxBus.Stub() {
        override fun registerTrustedWebUi(busHandle: Long, pluginId: String): Boolean {
            if (!PluginNative.isReady() || !callerHasHostSignature()) return false
            return PluginNative.registerTrustedWebUi(pluginId)
        }

        override fun sendPluginRequest(busHandle: Long, request: ByteArray): ByteArray {
            if (!PluginNative.isReady()) return ByteArray(0)
            return PluginNative.pluginRequest(busHandle, request)
        }

        override fun pollPluginEvent(busHandle: Long, sessionId: Long): ByteArray? {
            if (!PluginNative.isReady()) return null
            return PluginNative.pollPluginEvent(busHandle, sessionId)
        }

        override fun waitPluginEvent(
            busHandle: Long,
            sessionId: Long,
            timeoutMillis: Long
        ): ByteArray? {
            if (!PluginNative.isReady()) return null
            return PluginNative.waitPluginEvent(busHandle, sessionId, timeoutMillis)
        }

        override fun subscribePluginEvents(
            busHandle: Long,
            sessionId: Long,
            callback: IFelraxPluginEventCallback
        ) {
            val key = callback.asBinder()
            subscriptions.remove(key)?.close()
            EventSubscription(busHandle, sessionId, callback).also {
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

    override fun onBind(intent: Intent): IBinder = binder

    override fun onDestroy() {
        subscriptions.values.toList().forEach(EventSubscription::close)
        subscriptions.clear()
        super.onDestroy()
    }

    private inner class EventSubscription(
        private val busHandle: Long,
        private val sessionId: Long,
        private val callback: IFelraxPluginEventCallback
    ) : IBinder.DeathRecipient, AutoCloseable {
        private val active = AtomicBoolean(true)
        private val callbackBinder = callback.asBinder()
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

        private fun pump() {
            while (active.get()) {
                try {
                    if (!PluginNative.isReady()) {
                        Thread.sleep(100)
                        continue
                    }
                    val event = PluginNative.waitPluginEvent(busHandle, sessionId, 1_000)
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
            thread.interrupt()
        }
    }
}

package ee.felrax.android.ipc

import android.app.Service
import android.content.Intent
import android.os.IBinder
import android.os.RemoteCallbackList
import java.util.concurrent.ConcurrentLinkedQueue
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicBoolean
import ee.felrax.android.PluginNative

class FelraxBusService : Service() {
    private val callbacks = RemoteCallbackList<IFelraxBusListener>()
    private val exec = Executors.newSingleThreadExecutor()
    private val running = AtomicBoolean(false)
    private val pendingInbound = ConcurrentLinkedQueue<ByteArray>()
    private val flushingInbound = AtomicBoolean(false)

    private val binder = object : IFelraxBus.Stub() {
        override fun sendMessage(busHandle: Long, envelope: ByteArray): ByteArray {
            if (!PluginNative.isReady()) {
                queueInbound(envelope)
                return envelope
            }

            flushPendingInbound(busHandle)
            return PluginNative.sendMessage(busHandle, envelope)
        }

        override fun registerListener(busHandle: Long, listener: IFelraxBusListener) {
            callbacks.register(listener)
            startEventLoop(busHandle)
        }

        override fun unregisterListener(busHandle: Long, listener: IFelraxBusListener) {
            callbacks.unregister(listener)
        }
    }

    override fun onBind(intent: Intent): IBinder = binder

    private fun startEventLoop(busHandle: Long) {
        if (!running.compareAndSet(false, true)) return

        exec.execute {
            while (running.get()) {
                if (PluginNative.isReady()) {
                    flushPendingInbound(busHandle)
                }
                val ev = PluginNative.pollEvent(busHandle)
                if (ev != null) {
                    val n = callbacks.beginBroadcast()
                    for (i in 0 until n) {
                        try {
                            callbacks.getBroadcastItem(i).onEvent(ev)
                        } catch (_: Throwable) {
                        }
                    }
                    callbacks.finishBroadcast()
                } else {
                    try {
                        Thread.sleep(20)
                    } catch (_: InterruptedException) {
                    }
                }
            }
        }
    }

    private fun flushPendingInbound(busHandle: Long) {
        if (!flushingInbound.compareAndSet(false, true)) return
        try {
            while (PluginNative.isReady()) {
                val envelope = pendingInbound.poll() ?: return
                try {
                    PluginNative.sendMessage(busHandle, envelope)
                } catch (t: Throwable) {
                    pendingInbound.add(envelope)
                    return
                }
            }
        } finally {
            flushingInbound.set(false)
        }
    }

    private fun queueInbound(envelope: ByteArray) {
        // A restarted sticky service may exist for a long time before the UI
        // initializes Rust. Keep the newest bounded backlog in that interval.
        while (pendingInbound.size >= MAX_PENDING_INBOUND) {
            pendingInbound.poll() ?: break
        }
        pendingInbound.add(envelope.copyOf())
    }

    override fun onDestroy() {
        running.set(false)
        callbacks.kill()
        pendingInbound.clear()
        exec.shutdownNow()
        super.onDestroy()
    }

    private companion object {
        const val MAX_PENDING_INBOUND = 10_000
    }
}

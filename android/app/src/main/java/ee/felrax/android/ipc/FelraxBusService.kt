package ee.felrax.android.ipc

import android.app.Service
import android.content.Intent
import android.os.IBinder
import android.os.RemoteCallbackList
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicBoolean
import ee.felrax.android.PluginNative

class FelraxBusService : Service() {
    private val callbacks = RemoteCallbackList<IFelraxBusListener>()
    private val exec = Executors.newSingleThreadExecutor()
    private val running = AtomicBoolean(false)

    private val binder = object : IFelraxBus.Stub() {
        override fun sendMessage(busHandle: Long, envelope: ByteArray): ByteArray {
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

    override fun onDestroy() {
        running.set(false)
        callbacks.kill()
        exec.shutdownNow()
        super.onDestroy()
    }
}
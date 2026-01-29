package ee.felrax.sdk

import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.ServiceConnection
import android.os.IBinder
import com.google.protobuf.Timestamp
import java.util.UUID
import java.util.concurrent.CopyOnWriteArrayList
import ee.felrax.android.ipc.IFelraxBus
import ee.felrax.android.ipc.IFelraxBusListener
import felrax_message.FelraxMessage

class FelraxBusClient private constructor(
    private val ctx: Context,
    private val bus: IFelraxBus,
    val busHandle: Long
) {
    private val listeners = CopyOnWriteArrayList<(FelraxMessage.Envelope) -> Unit>()

    private val stubListener = object : IFelraxBusListener.Stub() {
        override fun onEvent(envelope: ByteArray) {
            val env = FelraxMessage.Envelope.parseFrom(envelope)
            for (l in listeners) l(env)
        }
    }

    fun close() {
        try { bus.unregisterListener(busHandle, stubListener) } catch (_: Throwable) {}
    }

    fun addEventListener(fn: (FelraxMessage.Envelope) -> Unit) {
        listeners.add(fn)
    }

    fun send(env: FelraxMessage.Envelope): FelraxMessage.Envelope {
        val out = bus.sendMessage(busHandle, env.toByteArray())
        return FelraxMessage.Envelope.parseFrom(out)
    }

    companion object {
        fun connect(
            context: Context,
            hostPackage: String,
            busHandle: Long,
            onConnected: (FelraxBusClient) -> Unit,
            onError: (Throwable) -> Unit
        ): ServiceConnection {
            val appCtx = context.applicationContext
            val intent = Intent("com.felrax.ipc.BIND_BUS").apply { setPackage(hostPackage) }

            val conn = object : ServiceConnection {
                override fun onServiceConnected(name: ComponentName, service: IBinder) {
                    try {
                        val bus = IFelraxBus.Stub.asInterface(service)
                        val client = FelraxBusClient(appCtx, bus, busHandle)
                        bus.registerListener(busHandle, client.stubListener)
                        onConnected(client)
                    } catch (t: Throwable) {
                        onError(t)
                    }
                }

                override fun onServiceDisconnected(name: ComponentName) {}
            }

            val ok = appCtx.bindService(intent, conn, Context.BIND_AUTO_CREATE)
            if (!ok) onError(IllegalStateException("bindService returned false"))
            return conn
        }

        fun makeAddPointEnvelope(senderUid: String, featureUid: String, lat: Double, lon: Double, rgba: Int, size: Float): FelraxMessage.Envelope {
            val ts = Timestamp.newBuilder().setSeconds(System.currentTimeMillis() / 1000).build()

            val style = FelraxMessage.Style.newBuilder()
                .setRgba(rgba)
                .setSize(size)
                .build()

            val p = FelraxMessage.Point.newBuilder().setLat(lat).setLon(lon).build()

            val feature = FelraxMessage.Feature.newBuilder()
                .setUid(featureUid)
                .setStyle(style)
                .setPos(p)
                .setPoint(p)
                .build()

            val cmd = FelraxMessage.Command.newBuilder()
                .setAddFeature(FelraxMessage.AddFeature.newBuilder().setFeature(feature).build())
                .build()

            return FelraxMessage.Envelope.newBuilder()
                .setVersion(FelraxMessage.Version.VERSION_1)
                .setUid(UUID.randomUUID().toString())
                .setTs(ts)
                .setSenderUid(senderUid)
                .setCommand(cmd)
                .build()
        }
    }
}

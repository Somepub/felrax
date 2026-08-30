package ee.felrax.runtime

import android.content.Context
import ee.felrax.android.PluginNative
import java.util.concurrent.ConcurrentHashMap

data class FelraxConfig(
    val transport: FelraxTransport? = null,
)

class FelraxRuntimeHandle internal constructor(
    val applicationContext: Context,
) : AutoCloseable {
    private val transports = ConcurrentHashMap<String, FelraxTransportBinding>()

    val isRunning: Boolean
        get() = FelraxRuntime.isRunning

    fun attachTransport(transport: FelraxTransport) {
        val binding = FelraxTransportBinding(transport)
        val previous = transports.put(transport.id, binding)
        previous?.close()
        try {
            binding.start()
        } catch (error: Throwable) {
            transports.remove(transport.id, binding)
            binding.close()
            throw error
        }
    }

    fun detachTransport(id: String) {
        transports.remove(id)?.close()
    }

    fun transportStatuses(): List<FelraxTransportStatus> =
        transports.values.map(FelraxTransportBinding::status).sortedBy(FelraxTransportStatus::id)

    fun startLocation() {
        ee.felrax.android.LocationProvider.startFromContext(applicationContext)
    }

    fun stopLocation() {
        ee.felrax.android.LocationProvider.stop()
    }

    fun stop() {
        transports.values.toList().forEach(FelraxTransportBinding::close)
        transports.clear()
    }

    override fun close() = stop()
}

object FelraxRuntime {
    @Volatile
    private var handle: FelraxRuntimeHandle? = null

    val isRunning: Boolean
        get() = runCatching(PluginNative::isReady).getOrDefault(false)

    @JvmStatic
    @JvmOverloads
    @Synchronized
    fun start(
        context: Context,
        config: FelraxConfig = FelraxConfig(),
    ): FelraxRuntimeHandle {
        handle?.takeIf { isRunning }?.let { existing ->
            config.transport?.let(existing::attachTransport)
            return existing
        }
        val appContext = context.applicationContext
        check(
            PluginNative.startRuntime(
                appContext,
                appContext.filesDir.absolutePath,
                config.transport == null,
            ),
        ) {
            "Unable to start Felrax runtime"
        }
        return FelraxRuntimeHandle(appContext).also { runtime ->
            handle = runtime
            config.transport?.let(runtime::attachTransport)
        }
    }

    @JvmStatic
    fun current(): FelraxRuntimeHandle? = handle?.takeIf { isRunning }

    @JvmStatic
    @Synchronized
    fun stop() {
        handle?.close()
        handle = null
    }

}

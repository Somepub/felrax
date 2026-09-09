package ee.felrax.runtime

import android.content.Context
import java.util.concurrent.ConcurrentHashMap

enum class FelraxGroupProtocol(val code: Int, val storageNamespace: String) {
    MLS(0, "mls"),
    STATIC_GROUP_KEY(1, "static-group-key"),
    TRANSPORT_ONLY(2, "transport-only"),
}

data class FelraxGroupProtocolConfig(
    val mls: Boolean = true,
    val staticGroupKey: Boolean = true,
    val transportOnly: Boolean = true,
) {
    internal val mask: Int
        get() = (if (mls) 1 else 0) or (if (staticGroupKey) 2 else 0) or (if (transportOnly) 4 else 0)
}

data class FelraxConfig(
    val transport: FelraxTransport? = null,
    val defaultProtocol: FelraxGroupProtocol? = null,
    val groupProtocols: FelraxGroupProtocolConfig = FelraxGroupProtocolConfig(),
    val dataNamespace: String? = null,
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
        LocationProvider.startFromContext(applicationContext)
    }

    fun stopLocation() {
        LocationProvider.stop()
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
        get() = runCatching(FelraxNative::isReady).getOrDefault(false)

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
        val namespace = config.dataNamespace?.trim()?.takeIf { it.isNotEmpty() }
            ?: config.defaultProtocol?.storageNamespace
        val runtimeDataDir = if (namespace == null ||
            config.defaultProtocol == FelraxGroupProtocol.MLS && config.dataNamespace == null
        ) {
            appContext.filesDir
        } else {
            appContext.filesDir.resolve("protocols").resolve(namespace)
        }
        check(
            FelraxNative.startRuntimeWithProtocol(
                appContext,
                runtimeDataDir.absolutePath,
                config.transport == null,
                config.defaultProtocol?.code ?: -1,
                config.groupProtocols.mask,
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

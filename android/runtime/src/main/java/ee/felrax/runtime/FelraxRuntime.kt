package ee.felrax.runtime

import android.content.Context
import java.util.concurrent.ConcurrentHashMap

enum class FelraxGroupProtocol(val code: Int, val storageNamespace: String) {
    STATIC_GROUP_KEY(1, "static-group-key"),
    TRANSPORT_ONLY(2, "transport-only"),
}

data class FelraxConfig(
    val transport: FelraxTransport? = null,
    val defaultProtocol: FelraxGroupProtocol = FelraxGroupProtocol.STATIC_GROUP_KEY,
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

    fun requestRouteHistory() {
        transports.values.forEach { it.requestRouteHistory() }
    }

    fun setUiVisible(visible: Boolean) {
        LocationProvider.setForegroundActive(visible)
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
        handle?.let { stale ->
            runCatching { stale.stop() }
            handle = null
        }
        val appContext = context.applicationContext
        val namespace = config.dataNamespace?.trim()?.takeIf { it.isNotEmpty() }
            ?: config.defaultProtocol.storageNamespace
        val runtimeDataDir = appContext.filesDir.resolve("protocols").resolve(namespace)
        check(
            FelraxNative.startRuntimeWithProtocol(
                appContext,
                runtimeDataDir.absolutePath,
                config.transport == null,
                config.defaultProtocol.code,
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

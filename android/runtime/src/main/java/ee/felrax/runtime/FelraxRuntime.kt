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

    fun waitNotification(timeoutMillis: Long): FelraxNotification? =
        FelraxNative.waitNotification(timeoutMillis)?.let(FelraxNotification::fromJson)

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
    @Volatile
    private var activeDataDirectory: String? = null
    @Volatile
    private var activeProtocol: FelraxGroupProtocol? = null

    val isRunning: Boolean
        get() = runCatching(FelraxNative::isRuntimeRunning).getOrDefault(false)

    @JvmStatic
    @JvmOverloads
    @Synchronized
    fun start(
        context: Context,
        config: FelraxConfig = FelraxConfig(),
    ): FelraxRuntimeHandle {
        val appContext = context.applicationContext
        val namespace = config.dataNamespace?.trim()?.takeIf { it.isNotEmpty() }
        val runtimeDataDir = when {
            namespace != null -> appContext.filesDir.resolve("protocols").resolve(namespace)
            config.defaultProtocol == FelraxGroupProtocol.STATIC_GROUP_KEY -> appContext.filesDir
            else -> appContext.filesDir.resolve("protocols")
                .resolve(config.defaultProtocol.storageNamespace)
        }
        handle?.takeIf { isRunning }?.let { existing ->
            check(
                activeDataDirectory == runtimeDataDir.absolutePath &&
                    activeProtocol == config.defaultProtocol,
            ) {
                "Felrax runtime is already running with a different data directory or group protocol"
            }
            config.transport?.let(existing::attachTransport)
            return existing
        }
        handle?.let { stale ->
            runCatching { stale.stop() }
            handle = null
        }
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
            activeDataDirectory = runtimeDataDir.absolutePath
            activeProtocol = config.defaultProtocol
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
        activeDataDirectory = null
        activeProtocol = null
    }

}

package ee.felrax.networkplugin

import android.util.Log
import felrax_message.FelraxMessage
import felrax_message.FelraxBusGrpc
import io.grpc.ManagedChannel
import io.grpc.ManagedChannelBuilder
import io.grpc.stub.StreamObserver
import java.util.concurrent.Executors
import java.util.concurrent.ScheduledExecutorService
import java.util.concurrent.TimeUnit

class GrpcClient(
    private val host: String,
    private val port: Int = 50051,
    private val listener: (FelraxMessage.Envelope) -> Unit
) {
    private val TAG = "felrax-network"
    private var executor: ScheduledExecutorService = Executors.newSingleThreadScheduledExecutor()
    @Volatile private var channel: ManagedChannel? = null
    @Volatile private var requestObserver: StreamObserver<FelraxMessage.Envelope>? = null
    private var asyncStub: FelraxBusGrpc.FelraxBusStub? = null
    @Volatile private var stopped = false

    private fun ensureExecutor() {
        if (executor.isShutdown || executor.isTerminated) {
            executor = Executors.newSingleThreadScheduledExecutor()
            Log.i(TAG, "executor recreated")
        }
    }

    fun start() {
        stopped = false
        ensureExecutor()
        executor.execute {
            if (channel != null && !channel!!.isShutdown) return@execute
            channel = ManagedChannelBuilder.forAddress(host, port)
                .usePlaintext()
                .executor(executor)
                .build()
            asyncStub = FelraxBusGrpc.newStub(channel)
            openStream()
            Log.i(TAG, "gRPC channel started to $host:$port")
        }
    }

    private fun openStream() {
        val stub = asyncStub ?: return
        val responseObserver = object : StreamObserver<FelraxMessage.Envelope> {
            override fun onNext(value: FelraxMessage.Envelope) {
                Log.i(TAG, "GrpcClient: onNext uid=${value.uid}")
                try {
                    listener(value)
                } catch (t: Throwable) {
                    Log.w(TAG, "listener threw", t)
                }
            }
            override fun onError(t: Throwable) {
                Log.w(TAG, "stream onError", t)
                scheduleReconnect()
            }
            override fun onCompleted() {
                Log.i(TAG, "stream completed by server")
                scheduleReconnect()
            }
        }

        try {
            val req = stub.stream(responseObserver)
            requestObserver = req
        } catch (t: Throwable) {
            Log.e(TAG, "failed to open stream", t)
            scheduleReconnect()
        }
    }

    fun fetch(
        types: List<String>,
        sinceUnixMs: Long,
        limit: Int,
        onEnvelope: (FelraxMessage.Envelope) -> Unit,
        onError: (Throwable) -> Unit
    ) {
        ensureExecutor()
        executor.execute {
            try {
                val stub = asyncStub ?: run {
                    onError(RuntimeException("gRPC not started"))
                    return@execute
                }
                val request = FelraxMessage.FetchRequest.newBuilder()
                    .addAllMessageTypes(types)
                    .setSinceUnixMs(sinceUnixMs)
                    .setLimit(limit)
                    .build()

                stub.fetch(request, object : StreamObserver<FelraxMessage.Envelope> {
                    override fun onNext(value: FelraxMessage.Envelope) {
                        try {
                            onEnvelope(value)
                        } catch (t: Throwable) {
                            Log.w(TAG, "fetch onEnvelope threw", t)
                        }
                    }
                    override fun onError(t: Throwable) {
                        Log.e(TAG, "fetch onError", t)
                        onError(t)
                    }
                    override fun onCompleted() {
                        Log.i(TAG, "fetch completed")
                    }
                })
            } catch (t: Throwable) {
                Log.e(TAG, "fetch failed", t)
                onError(t)
            }
        }
    }

    fun sendEnvelope(env: FelraxMessage.Envelope) {
        if (stopped) return
        ensureExecutor()
        executor.execute {
            try {
                val ro = requestObserver
                if (ro == null) {
                    Log.w(TAG, "requestObserver is null; opening stream and retrying")
                    openStream()
                    executor.schedule({ sendEnvelope(env) }, 300, TimeUnit.MILLISECONDS)
                    return@execute
                }
                ro.onNext(env)
            } catch (t: Throwable) {
                Log.e(TAG, "sendEnvelope failed", t)
            }
        }
    }

    fun sendUnary(env: FelraxMessage.Envelope, callback: (FelraxMessage.Ack?) -> Unit) {
        ensureExecutor()
        executor.execute {
            try {
                val blockingStub = FelraxBusGrpc.newBlockingStub(channel)
                val ack = blockingStub.send(env)
                callback(ack)
            } catch (t: Throwable) {
                Log.e(TAG, "sendUnary failed", t)
                callback(null)
            }
        }
    }

    private fun scheduleReconnect() {
        ensureExecutor()
        executor.schedule({
            Log.i(TAG, "Reconnecting stream...")
            openStream()
        }, 1000, TimeUnit.MILLISECONDS)
    }

    fun stop() {
        stopped = true
        try { requestObserver?.onCompleted() } catch (_: Throwable) {}
        requestObserver = null
        try { channel?.shutdown()?.awaitTermination(3, TimeUnit.SECONDS) } catch (_: Throwable) {}
        channel = null
        asyncStub = null
        executor.shutdownNow()
    }
}

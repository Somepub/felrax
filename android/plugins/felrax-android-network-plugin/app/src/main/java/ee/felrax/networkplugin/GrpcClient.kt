package ee.felrax.networkplugin

import android.util.Log
import felrax_message.FelraxMessage
import felrax_message.FelraxBusGrpc
import io.grpc.ManagedChannel
import io.grpc.ManagedChannelBuilder
import io.grpc.stub.StreamObserver
import java.util.concurrent.ConcurrentLinkedDeque
import java.util.concurrent.Executors
import java.util.concurrent.ScheduledExecutorService
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicLong

class GrpcClient(
    private val host: String,
    private val port: Int = 50051,
    private val listener: (FelraxMessage.Envelope) -> Unit,
    private val onStreamConnected: (Long) -> Unit = {}
) {
    private data class FeatureMutation(val uid: String, val visible: Boolean)

    private val TAG = "felrax-network"
    private var executor: ScheduledExecutorService = Executors.newSingleThreadScheduledExecutor()
    @Volatile private var channel: ManagedChannel? = null
    @Volatile private var requestObserver: StreamObserver<FelraxMessage.Envelope>? = null
    private var asyncStub: FelraxBusGrpc.FelraxBusStub? = null
    @Volatile private var stopped = false
    private val reconnectScheduled = AtomicBoolean(false)
    private val streamGeneration = AtomicLong(0)
    private val pendingOutbound = ConcurrentLinkedDeque<FelraxMessage.Envelope>()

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
            ensureChannel()
            openStream()
            Log.i(TAG, "gRPC channel started to $host:$port")
        }
    }

    private fun ensureChannel() {
        val current = channel
        if (current != null && !current.isShutdown && !current.isTerminated) return

        channel = ManagedChannelBuilder.forAddress(host, port)
            .usePlaintext()
            .executor(executor)
            .build()
        asyncStub = FelraxBusGrpc.newStub(channel).withWaitForReady()
    }

    private fun openStream() {
        val stub = asyncStub ?: return
        val generation = streamGeneration.incrementAndGet()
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
                if (streamGeneration.get() == generation) {
                    requestObserver = null
                    scheduleReconnect()
                }
            }
            override fun onCompleted() {
                Log.i(TAG, "stream completed by server")
                if (streamGeneration.get() == generation) {
                    requestObserver = null
                    scheduleReconnect()
                }
            }
        }

        try {
            val req = stub.stream(responseObserver)
            requestObserver = req
            reconnectScheduled.set(false)
            flushPendingOutbound(req)
            onStreamConnected(generation)
        } catch (t: Throwable) {
            Log.e(TAG, "failed to open stream", t)
            scheduleReconnect()
        }
    }

    fun fetch(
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
                    .setSinceUnixMs(sinceUnixMs)
                    .setLimit(limit)
                    .build()

                val fetched = mutableListOf<FelraxMessage.Envelope>()
                stub.fetch(request, object : StreamObserver<FelraxMessage.Envelope> {
                    override fun onNext(value: FelraxMessage.Envelope) {
                        fetched.add(value)
                    }
                    override fun onError(t: Throwable) {
                        Log.e(TAG, "fetch onError", t)
                        onError(t)
                    }
                    override fun onCompleted() {
                        val filtered = buildMapSnapshot(fetched)
                        Log.i(
                            TAG,
                            "fetch completed: received=${fetched.size}, replaying=${filtered.size}"
                        )
                        filtered.forEach { value ->
                            try {
                                onEnvelope(value)
                            } catch (t: Throwable) {
                                Log.w(TAG, "fetch onEnvelope threw", t)
                            }
                        }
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
            val ro = requestObserver
            if (ro == null) {
                pendingOutbound.addLast(env)
                scheduleReconnect()
                return@execute
            }
            try {
                ro.onNext(env)
            } catch (t: Throwable) {
                Log.e(TAG, "sendEnvelope failed; queueing for reconnect", t)
                pendingOutbound.addFirst(env)
                requestObserver = null
                scheduleReconnect()
            }
        }
    }

    private fun buildMapSnapshot(
        messages: List<FelraxMessage.Envelope>
    ): List<FelraxMessage.Envelope> {
        val nowSeconds = System.currentTimeMillis() / 1000L
        val latestPli = mutableMapOf<String, Pair<Long, Int>>()
        val latestFeature = mutableMapOf<String, Pair<Int, Boolean>>()
        val latestEncrypted =
            mutableMapOf<com.google.protobuf.ByteString, Pair<Int, Boolean>>()

        messages.forEachIndexed { index, env ->
            if (env.hasEncrypted()) {
                val encrypted = env.encrypted
                if (!encrypted.snapshotKey.isEmpty &&
                    (encrypted.expiresAt == 0L || nowSeconds <= encrypted.expiresAt)
                ) {
                    latestEncrypted[encrypted.snapshotKey] =
                        Pair(index, encrypted.snapshotVisible)
                }
                return@forEachIndexed
            }
            val pli = pliFrom(env)
            if (pli != null && nowSeconds - pli.ts <= MAX_FETCHED_PLI_AGE_SECONDS) {
                val current = latestPli[pli.uid]
                if (current == null || pli.ts >= current.first) {
                    latestPli[pli.uid] = Pair(pli.ts, index)
                }
            } else {
                val mutation = featureMutation(env) ?: return@forEachIndexed
                latestFeature[mutation.uid] = Pair(index, mutation.visible)
            }
        }

        return messages.filterIndexed { index, env ->
            if (env.hasEncrypted()) {
                val encrypted = env.encrypted
                if (encrypted.snapshotKey.isEmpty) {
                    return@filterIndexed true
                }
                return@filterIndexed (
                    (encrypted.expiresAt == 0L || nowSeconds <= encrypted.expiresAt) &&
                        latestEncrypted[encrypted.snapshotKey] == Pair(index, true)
                    )
            }
            val pli = pliFrom(env)
            if (pli != null) {
                nowSeconds - pli.ts <= MAX_FETCHED_PLI_AGE_SECONDS &&
                    latestPli[pli.uid] == Pair(pli.ts, index)
            } else {
                val mutation = featureMutation(env) ?: return@filterIndexed false
                latestFeature[mutation.uid] == Pair(index, true)
            }
        }
    }

    private fun featureMutation(env: FelraxMessage.Envelope): FeatureMutation? {
        return when {
            env.hasCommand() && env.command.hasAddFeature() &&
                env.command.addFeature.hasFeature() ->
                FeatureMutation(env.command.addFeature.feature.uid, true)
            env.hasCommand() && env.command.hasUpdateFeature() &&
                env.command.updateFeature.hasFeature() ->
                FeatureMutation(env.command.updateFeature.feature.uid, true)
            env.hasCommand() && env.command.hasRemoveFeature() ->
                FeatureMutation(env.command.removeFeature.uid, false)
            env.hasEvent() && env.event.hasFeatureAdded() &&
                env.event.featureAdded.hasFeature() ->
                FeatureMutation(env.event.featureAdded.feature.uid, true)
            env.hasEvent() && env.event.hasFeatureUpdated() &&
                env.event.featureUpdated.hasFeature() ->
                FeatureMutation(env.event.featureUpdated.feature.uid, true)
            env.hasEvent() && env.event.hasFeatureRemoved() ->
                FeatureMutation(env.event.featureRemoved.uid, false)
            else -> null
        }
    }

    private fun pliFrom(env: FelraxMessage.Envelope): FelraxMessage.Pli? {
        return when {
            env.hasCommand() && env.command.hasUpdatePli() &&
                env.command.updatePli.hasLocation() -> env.command.updatePli.location
            env.hasEvent() && env.event.hasPliUpdated() &&
                env.event.pliUpdated.hasLocation() -> env.event.pliUpdated.location
            else -> null
        }
    }

    private fun flushPendingOutbound(observer: StreamObserver<FelraxMessage.Envelope>) {
        while (true) {
            val env = pendingOutbound.pollFirst() ?: break
            try {
                observer.onNext(env)
            } catch (t: Throwable) {
                pendingOutbound.addFirst(env)
                requestObserver = null
                scheduleReconnect()
                break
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
        if (stopped || !reconnectScheduled.compareAndSet(false, true)) return
        ensureExecutor()
        executor.schedule({
            if (stopped) return@schedule
            Log.i(TAG, "Reconnecting stream...")
            ensureChannel()
            openStream()
        }, 1000, TimeUnit.MILLISECONDS)
    }

    fun stop() {
        stopped = true
        reconnectScheduled.set(false)
        try { requestObserver?.onCompleted() } catch (_: Throwable) {}
        requestObserver = null
        try { channel?.shutdown()?.awaitTermination(3, TimeUnit.SECONDS) } catch (_: Throwable) {}
        channel = null
        asyncStub = null
        executor.shutdownNow()
    }

    private companion object {
        const val MAX_FETCHED_PLI_AGE_SECONDS = 60L * 60L
    }
}

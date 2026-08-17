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
    private val onStreamConnected: (Long) -> Unit = {},
    private val onStreamDisconnected: (Long) -> Unit = {}
) {

    private val TAG = "felrax-network"
    private var executor: ScheduledExecutorService = Executors.newSingleThreadScheduledExecutor()
    @Volatile private var channel: ManagedChannel? = null
    @Volatile private var requestObserver: StreamObserver<FelraxMessage.Envelope>? = null
    private var asyncStub: FelraxBusGrpc.FelraxBusStub? = null
    @Volatile private var stopped = false
    private val reconnectScheduled = AtomicBoolean(false)
    private val streamGeneration = AtomicLong(0)
    private val pendingOutbound = ConcurrentLinkedDeque<FelraxMessage.Envelope>()
    @Volatile private var streamOpenedAtNanos = 0L
    @Volatile private var lastInboundAtNanos = 0L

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
            .keepAliveTime(KEEPALIVE_TIME_SECONDS, TimeUnit.SECONDS)
            .keepAliveTimeout(KEEPALIVE_TIMEOUT_SECONDS, TimeUnit.SECONDS)
            .keepAliveWithoutCalls(true)
            .build()
        asyncStub = FelraxBusGrpc.newStub(channel).withWaitForReady()
    }

    private fun openStream() {
        val stub = asyncStub ?: return
        val generation = streamGeneration.incrementAndGet()
        val openedAt = System.nanoTime()
        val responseObserver = object : StreamObserver<FelraxMessage.Envelope> {
            override fun onNext(value: FelraxMessage.Envelope) {
                lastInboundAtNanos = System.nanoTime()
                Log.d(TAG, "gRPC received message=${value.transportUid.shortLogId()}")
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
                    onStreamDisconnected(generation)
                    scheduleReconnect()
                }
            }
            override fun onCompleted() {
                Log.i(TAG, "stream completed by server")
                if (streamGeneration.get() == generation) {
                    requestObserver = null
                    onStreamDisconnected(generation)
                    scheduleReconnect()
                }
            }
        }

        try {
            val req = stub.stream(responseObserver)
            requestObserver = req
            streamOpenedAtNanos = openedAt
            lastInboundAtNanos = openedAt
            reconnectScheduled.set(false)
            flushPendingOutbound(req)
            onStreamConnected(generation)
        } catch (t: Throwable) {
            Log.e(TAG, "failed to open stream", t)
            scheduleReconnect()
        }
    }

    fun fetchPage(
        afterCursor: Long,
        beforeCursor: Long,
        limit: Int,
        newestFirst: Boolean,
        onPage: (FelraxMessage.FetchPage) -> Unit,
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
                    .setAfterCursor(afterCursor)
                    .setBeforeCursor(beforeCursor)
                    .setLimit(limit)
                    .setNewestFirst(newestFirst)
                    .setMaxBytes(256 * 1024)
                    .build()

                stub.withDeadlineAfter(FETCH_DEADLINE_SECONDS, TimeUnit.SECONDS)
                    .fetch(request, object : StreamObserver<FelraxMessage.FetchPage> {
                    override fun onNext(value: FelraxMessage.FetchPage) {
                        try {
                            onPage(value)
                        } catch (t: Throwable) {
                            Log.w(TAG, "fetch page callback threw", t)
                            onError(t)
                        }
                    }
                    override fun onError(t: Throwable) {
                        Log.e(TAG, "fetch onError", t)
                        onError(t)
                    }
                    override fun onCompleted() = Unit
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
            if (streamHasBeenUnconfirmedTooLong()) {
                pendingOutbound.addLast(env)
                resetTransport("stream received nothing for ${STREAM_CONFIRMATION_TIMEOUT_MINUTES}m")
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

    fun reconnectNow(reason: String) {
        if (stopped) return
        ensureExecutor()
        executor.execute {
            if (stopped) return@execute
            resetTransport(reason)
        }
    }

    private fun streamHasBeenUnconfirmedTooLong(): Boolean {
        val lastConfirmation = maxOf(streamOpenedAtNanos, lastInboundAtNanos)
        if (lastConfirmation == 0L) return true
        return System.nanoTime() - lastConfirmation >=
            TimeUnit.MINUTES.toNanos(STREAM_CONFIRMATION_TIMEOUT_MINUTES)
    }

    private fun resetTransport(reason: String) {
        Log.i(TAG, "Resetting gRPC transport: $reason")
        val disconnectedGeneration = streamGeneration.get()
        streamGeneration.incrementAndGet()
        requestObserver = null
        streamOpenedAtNanos = 0L
        lastInboundAtNanos = 0L
        reconnectScheduled.set(false)
        if (disconnectedGeneration != 0L) {
            onStreamDisconnected(disconnectedGeneration)
        }
        try {
            channel?.shutdownNow()
        } catch (_: Throwable) {
        }
        channel = null
        asyncStub = null

        ensureChannel()
        openStream()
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
        const val FETCH_DEADLINE_SECONDS = 20L
        const val KEEPALIVE_TIME_SECONDS = 30L
        const val KEEPALIVE_TIMEOUT_SECONDS = 10L
        const val STREAM_CONFIRMATION_TIMEOUT_MINUTES = 10L
    }
}

package ee.felrax.android

import android.util.Log
import com.google.protobuf.ByteString
import com.google.protobuf.Timestamp
import felrax_message.FelraxBusGrpc
import felrax_message.FelraxMessage
import io.grpc.ManagedChannel
import io.grpc.ManagedChannelBuilder
import io.grpc.stub.StreamObserver
import java.time.Instant
import java.util.UUID
import java.util.concurrent.Executors
import java.util.concurrent.ScheduledExecutorService
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicLong

/**
 * Sends camera JPEG frames directly to the gRPC server without going through
 * PluginBus or Binder IPC at all.  Binder has a 1 MB shared transaction buffer
 * and is not designed for continuous video data — this bypasses it entirely.
 *
 * Usage:
 *   CameraGrpcSender.start("212.227.39.208", 50051, deviceUid)
 *   // camera frames now flow via CameraJni → onCameraFrame() → gRPC directly
 *   CameraGrpcSender.stop()
 */
object CameraGrpcSender {
    private const val TAG = "felrax-cam-grpc"

    private val executor: ScheduledExecutorService =
        Executors.newSingleThreadScheduledExecutor()

    @Volatile private var channel: ManagedChannel? = null
    @Volatile private var requestObserver: StreamObserver<FelraxMessage.Envelope>? = null
    @Volatile private var deviceUid: String = ""
    @Volatile private var streamUid: String = ""
    @Volatile private var running = false

    private val frameSeq = AtomicLong(0)

    fun start(host: String, port: Int, uid: String) {
        if (running) return
        running = true
        deviceUid = uid
        streamUid = uid   // use device uid as stream identifier

        executor.execute {
            try {
                channel = ManagedChannelBuilder.forAddress(host, port)
                    .usePlaintext()
                    .executor(executor)
                    .build()
                openStream()
                Log.i(TAG, "Camera gRPC sender started → $host:$port")
            } catch (t: Throwable) {
                Log.e(TAG, "start failed", t)
            }
        }
    }

    fun stop() {
        running = false
        executor.execute {
            try { requestObserver?.onCompleted() } catch (_: Throwable) {}
            try { channel?.shutdown()?.awaitTermination(2, TimeUnit.SECONDS) } catch (_: Throwable) {}
            requestObserver = null
            channel = null
            Log.i(TAG, "Camera gRPC sender stopped")
        }
    }

    /** Called by CameraCapture when a new JPEG frame is ready. */
    fun sendFrame(jpegBytes: ByteArray, width: Int, height: Int) {
        if (!running) return
        executor.execute {
            val ro = requestObserver
            if (ro == null) {
                openStream()
                return@execute   // drop this frame, stream will be ready for next
            }
            try {
                val now = Instant.now()
                val env = FelraxMessage.Envelope.newBuilder()
                    .setVersion(FelraxMessage.Version.VERSION_1)
                    .setUid(UUID.randomUUID().toString())
                    .setSenderUid(deviceUid)
                    .setTs(
                        Timestamp.newBuilder()
                            .setSeconds(now.epochSecond)
                            .setNanos(now.nano)
                            .build()
                    )
                    .setCommand(
                        FelraxMessage.Command.newBuilder()
                            .setVideoFrame(
                                FelraxMessage.VideoFrame.newBuilder()
                                    .setStreamUid(streamUid)
                                    .setWidth(width)
                                    .setHeight(height)
                                    .setJpegData(ByteString.copyFrom(jpegBytes))
                                    .setFrameSeq(frameSeq.getAndIncrement())
                                    .build()
                            )
                            .build()
                    )
                    .build()
                ro.onNext(env)
            } catch (t: Throwable) {
                Log.w(TAG, "sendFrame failed, reopening stream", t)
                requestObserver = null
                scheduleReconnect()
            }
        }
    }

    private fun openStream() {
        val ch = channel ?: return
        val stub = FelraxBusGrpc.newStub(ch)
        val responseObserver = object : StreamObserver<FelraxMessage.Envelope> {
            override fun onNext(value: FelraxMessage.Envelope) { /* ignore server→sender */ }
            override fun onError(t: Throwable) {
                Log.w(TAG, "stream error", t)
                requestObserver = null
                if (running) scheduleReconnect()
            }
            override fun onCompleted() {
                requestObserver = null
                if (running) scheduleReconnect()
            }
        }
        requestObserver = stub.stream(responseObserver)
    }

    private fun scheduleReconnect() {
        executor.schedule({ openStream() }, 1000, TimeUnit.MILLISECONDS)
    }
}

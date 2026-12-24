package app.felrax

import android.app.Activity
import android.content.Context
import android.content.ComponentCallbacks2
import android.content.ContextWrapper
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.util.AttributeSet
import android.util.Log
import android.view.MotionEvent
import android.view.Surface
import android.graphics.SurfaceTexture
import android.view.TextureView
import android.content.res.Configuration
import ee.felrax.rust.ime.glue.ImeView

class FelraxMapView @JvmOverloads constructor(
    context: Context,
    attrs: AttributeSet? = null,
) : TextureView(context, attrs), TextureView.SurfaceTextureListener, ComponentCallbacks2 {
    private var nativeHandle = 0L
    private var destroyed = false
    private var surfaceAttached = false
    private var mapSurface: Surface? = null
    private var surfaceReadyChecks = 0
    private var frameRateRequested = false
    private var decoderRegistered = false
    private var attachAttempts = 0
    private var attachRetryDelayMs = INITIAL_ATTACH_RETRY_MS
    private var surfaceRecoveryAttempts = 0
    private var callbacksRegistered = false
    private val retryHandler = Handler(Looper.getMainLooper())
    private val retryRunnable = Runnable { attachSurface() }
    private val pendingMoves = LinkedHashMap<Int, PendingMove>()
    private var moveScheduled = false
    private val moveRunnable = Runnable {
        moveScheduled = false
        flushMoves()
    }

    init {
        surfaceTextureListener = this
        isFocusable = true
        isFocusableInTouchMode = true
    }

    override fun onAttachedToWindow() {
        super.onAttachedToWindow()
        if (!callbacksRegistered) {
            context.applicationContext.registerComponentCallbacks(this)
            callbacksRegistered = true
        }
    }

    override fun onDetachedFromWindow() {
        if (callbacksRegistered) {
            context.applicationContext.unregisterComponentCallbacks(this)
            callbacksRegistered = false
        }
        super.onDetachedFromWindow()
    }

    override fun onConfigurationChanged(newConfig: Configuration) = Unit

    override fun onLowMemory() {
        nativeMemoryTrim(nativeHandle, true)
    }

    override fun onTrimMemory(level: Int) {
        if (level >= ComponentCallbacks2.TRIM_MEMORY_RUNNING_LOW) {
            nativeMemoryTrim(nativeHandle, true)
        } else if (level >= ComponentCallbacks2.TRIM_MEMORY_RUNNING_MODERATE) {
            nativeMemoryTrim(nativeHandle, false)
        }
    }

    override fun onSurfaceTextureAvailable(surfaceTexture: SurfaceTexture, width: Int, height: Int) {
        destroyed = false
        surfaceAttached = false
        surfaceReadyChecks = 0
        frameRateRequested = false
        attachAttempts = 0
        attachRetryDelayMs = INITIAL_ATTACH_RETRY_MS
        surfaceRecoveryAttempts = 0
        mapSurface = Surface(surfaceTexture)
        requestDisplayFrameRate()
        attachSurface(width, height)
    }

    override fun onSurfaceTextureSizeChanged(surfaceTexture: SurfaceTexture, width: Int, height: Int) {
        destroyed = false
        attachSurface(width, height)
    }

    private fun requestDisplayFrameRate() {
        if (frameRateRequested) return
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R) return
        val surface = mapSurface?.takeIf { it.isValid } ?: return
        val target = 60f
        try {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                surface.setFrameRate(
                    target,
                    Surface.FRAME_RATE_COMPATIBILITY_DEFAULT,
                    Surface.CHANGE_FRAME_RATE_ONLY_IF_SEAMLESS,
                )
            } else {
                surface.setFrameRate(target, Surface.FRAME_RATE_COMPATIBILITY_DEFAULT)
            }
            frameRateRequested = true
            Log.i(TAG, "Requested map surface frame rate ${target}Hz")
        } catch (error: Throwable) {
            Log.w(TAG, "Unable to request the map surface frame rate", error)
        }
    }

    override fun onSurfaceTextureDestroyed(surfaceTexture: SurfaceTexture): Boolean {
        destroyed = true
        frameRateRequested = false
        retryHandler.removeCallbacks(retryRunnable)
        removeCallbacks(moveRunnable)
        pendingMoves.clear()
        moveScheduled = false
        surfaceRecoveryAttempts = 0
        if (surfaceAttached) {
            nativeHandle.takeIf { it != 0L }?.let { nativeSurfaceDestroyed(it) }
            surfaceAttached = false
        }
        mapSurface?.release()
        mapSurface = null
        return true
    }

    override fun onSurfaceTextureUpdated(surfaceTexture: SurfaceTexture) = Unit

    override fun onTouchEvent(event: MotionEvent): Boolean {
        val handle = nativeHandle
        if (handle == 0L || destroyed) return true
        val action = event.actionMasked
        when (action) {
            MotionEvent.ACTION_MOVE -> {
                for (index in 0 until event.pointerCount) {
                    pendingMoves[event.getPointerId(index)] = PendingMove(
                        event.getX(index),
                        event.getY(index),
                    )
                }
                if (!moveScheduled) {
                    moveScheduled = true
                    postOnAnimation(moveRunnable)
                }
            }
            MotionEvent.ACTION_CANCEL -> {
                flushMoves()
                for (index in 0 until event.pointerCount) {
                    nativeTouch(handle, action, event.getPointerId(index), event.getX(index), event.getY(index))
                }
            }
            else -> {
                flushMoves()
                val index = event.actionIndex.coerceIn(0, event.pointerCount - 1)
                nativeTouch(handle, action, event.getPointerId(index), event.getX(index), event.getY(index))
            }
        }
        if (action == MotionEvent.ACTION_UP) performClick()
        return true
    }

    override fun performClick(): Boolean {
        super.performClick()
        return true
    }

    fun close() {
        destroyed = true
        retryHandler.removeCallbacks(retryRunnable)
        removeCallbacks(moveRunnable)
        pendingMoves.clear()
        moveScheduled = false
        val handle = nativeHandle
        nativeHandle = 0L
        if (handle != 0L) {
            if (surfaceAttached) nativeSurfaceDestroyed(handle)
            surfaceAttached = false
            nativeDestroy(handle)
        }
        mapSurface?.release()
        mapSurface = null
    }

    private fun attachSurface(width: Int = this.width, height: Int = this.height) {
        if (destroyed) return
        val surface = mapSurface?.takeIf { it.isValid } ?: return
        registerCameraDecoder()
        if (nativeHandle == 0L) {
            val activity = context.findActivity()
            if (activity == null) {
                retryRuntime("Activity context is not available")
                return
            }
            ImeView.from(activity).setImeViewport(this)
            nativeHandle = nativeCreate(
                context.filesDir.absolutePath,
                resources.displayMetrics.density,
                activity,
            )
        }
        if (nativeHandle == 0L) {
            retryRuntime("Runtime is not ready")
            return
        }
        retryHandler.removeCallbacks(retryRunnable)
        attachAttempts = 0
        attachRetryDelayMs = INITIAL_ATTACH_RETRY_MS
        if (!surfaceAttached) {
            nativeSurfaceCreated(nativeHandle, surface)
            surfaceAttached = true
            surfaceReadyChecks = 0
            retryHandler.postDelayed(retryRunnable, ATTACH_RETRY_MS)
            return
        }
        if (nativeSurfaceFailed(nativeHandle)) {
            if (surfaceRecoveryAttempts >= MAX_SURFACE_RECOVERY_ATTEMPTS) {
                Log.e(
                    TAG,
                    "Embedded Felrax map renderer failed $surfaceRecoveryAttempts times; " +
                        "waiting for the next surface recreation",
                )
                retryHandler.removeCallbacks(retryRunnable)
                return
            }
            surfaceRecoveryAttempts++
            Log.w(
                TAG,
                "Embedded Felrax map renderer failed; recreating it " +
                    "(attempt $surfaceRecoveryAttempts/$MAX_SURFACE_RECOVERY_ATTEMPTS)",
            )
            val failedHandle = nativeHandle
            nativeHandle = 0L
            surfaceAttached = false
            surfaceReadyChecks = 0
            nativeDestroy(failedHandle)
            retryHandler.postDelayed(retryRunnable, SURFACE_RECOVERY_DELAY_MS)
            return
        }
        if (!nativeSurfaceReady(nativeHandle)) {
            nativeSurfaceChanged(
                nativeHandle,
                width.coerceAtLeast(1),
                height.coerceAtLeast(1),
            )
            surfaceReadyChecks++
            if (surfaceReadyChecks == READY_WAIT_WARNING_CHECKS) {
                Log.w(
                    TAG,
                    "Embedded Felrax map renderer is still waiting for its first frame",
                )
            }
            retryHandler.postDelayed(retryRunnable, ATTACH_RETRY_MS)
            return
        }
        surfaceRecoveryAttempts = 0
        nativeSurfaceChanged(nativeHandle, width.coerceAtLeast(1), height.coerceAtLeast(1))
    }

    private fun registerCameraDecoder() {
        if (decoderRegistered) return
        try {
            CameraSender.storeDecoderClass(HardwareDecoder::class.java)
            decoderRegistered = true
            Log.i(TAG, "Embedded Android video decoder registered")
        } catch (error: Throwable) {
            Log.e(TAG, "Unable to register the embedded Android video decoder", error)
        }
    }

    private fun retryRuntime(reason: String) {
        attachAttempts++
        if (attachAttempts % RUNTIME_RETRY_LOG_INTERVAL == 0) {
            Log.w(
                TAG,
                "Felrax map startup is still waiting: $reason " +
                    "(attempt $attachAttempts); retrying while the surface is active",
            )
        }
        retryHandler.removeCallbacks(retryRunnable)
        retryHandler.postDelayed(retryRunnable, attachRetryDelayMs)
        attachRetryDelayMs = (attachRetryDelayMs * 2).coerceAtMost(MAX_ATTACH_RETRY_MS)
    }

    private fun flushMoves() {
        if (pendingMoves.isEmpty()) return
        val handle = nativeHandle
        if (handle == 0L || destroyed) {
            pendingMoves.clear()
            return
        }
        val moves = pendingMoves.toMap()
        pendingMoves.clear()
        moves.forEach { (id, move) ->
            nativeTouch(handle, MotionEvent.ACTION_MOVE, id, move.x, move.y)
        }
    }

    private external fun nativeCreate(dataDir: String, pixelsPerPoint: Float, activity: Activity): Long
    private external fun nativeSurfaceCreated(handle: Long, surface: android.view.Surface)
    private external fun nativeSurfaceChanged(handle: Long, width: Int, height: Int)
    private external fun nativeSurfaceDestroyed(handle: Long)
    private external fun nativeSurfaceReady(handle: Long): Boolean
    private external fun nativeSurfaceFailed(handle: Long): Boolean
    private external fun nativeTouch(handle: Long, action: Int, id: Int, x: Float, y: Float)
    private external fun nativeMemoryTrim(handle: Long, aggressive: Boolean)
    private external fun nativeDestroy(handle: Long)

    companion object {
        private const val TAG = "felrax-map-view"
        private const val ATTACH_RETRY_MS = 100L
        private const val SURFACE_RECOVERY_DELAY_MS = 250L
        private const val INITIAL_ATTACH_RETRY_MS = 100L
        private const val MAX_ATTACH_RETRY_MS = 2_000L
        private const val RUNTIME_RETRY_LOG_INTERVAL = 30
        private const val MAX_SURFACE_RECOVERY_ATTEMPTS = 3
        private const val READY_WAIT_WARNING_CHECKS = 50

        init {
            System.loadLibrary("felrax_android")
        }
    }

    private data class PendingMove(val x: Float, val y: Float)
}

private tailrec fun Context.findActivity(): Activity? = when (this) {
    is Activity -> this
    is ContextWrapper -> baseContext.findActivity()
    else -> null
}

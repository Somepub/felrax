package ee.felrax.android

import android.app.Activity
import android.content.Context
import android.content.ContextWrapper
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.util.AttributeSet
import android.util.Log
import android.view.MotionEvent
import android.view.Surface
import android.view.SurfaceHolder
import android.view.SurfaceView

class FelraxMapView @JvmOverloads constructor(
    context: Context,
    attrs: AttributeSet? = null,
) : SurfaceView(context, attrs), SurfaceHolder.Callback {
    private var nativeHandle = 0L
    private var destroyed = false
    private var attachAttempts = 0
    private val retryHandler = Handler(Looper.getMainLooper())
    private val retryRunnable = Runnable { attachSurface() }

    init {
        holder.addCallback(this)
        isFocusable = true
        isFocusableInTouchMode = true
    }

    override fun surfaceCreated(holder: SurfaceHolder) {
        destroyed = false
        attachAttempts = 0
    }

    override fun surfaceChanged(holder: SurfaceHolder, format: Int, width: Int, height: Int) {
        destroyed = false
        requestDisplayFrameRate(holder)
        attachSurface(width, height)
    }


    private fun requestDisplayFrameRate(holder: SurfaceHolder) {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R) return
        val surface = holder.surface?.takeIf { it.isValid } ?: return
        val target = display?.supportedModes?.maxOfOrNull { mode -> mode.refreshRate } ?: return
        if (target <= 0f) return
        try {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                surface.setFrameRate(
                    target,
                    Surface.FRAME_RATE_COMPATIBILITY_DEFAULT,
                    Surface.CHANGE_FRAME_RATE_ALWAYS,
                )
            } else {
                surface.setFrameRate(target, Surface.FRAME_RATE_COMPATIBILITY_DEFAULT)
            }
            Log.i(TAG, "Requested map surface frame rate ${target}Hz")
        } catch (error: Throwable) {
            Log.w(TAG, "Unable to request the map surface frame rate", error)
        }
    }

    override fun surfaceDestroyed(holder: SurfaceHolder) {
        destroyed = true
        retryHandler.removeCallbacks(retryRunnable)
        nativeHandle.takeIf { it != 0L }?.let { nativeSurfaceDestroyed(it) }
    }

    override fun onTouchEvent(event: MotionEvent): Boolean {
        val handle = nativeHandle
        if (handle == 0L || destroyed) return true
        val action = event.actionMasked
        when (action) {
            MotionEvent.ACTION_MOVE -> {
                for (index in 0 until event.pointerCount) {
                    nativeTouch(handle, action, event.getPointerId(index), event.getX(index), event.getY(index))
                }
            }
            else -> {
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
        retryHandler.removeCallbacks(retryRunnable)
        val handle = nativeHandle
        nativeHandle = 0L
        if (handle != 0L) {
            nativeSurfaceDestroyed(handle)
            nativeDestroy(handle)
        }
    }

    private fun attachSurface(width: Int = this.width, height: Int = this.height) {
        if (destroyed) return
        val surface = holder.surface?.takeIf { it.isValid } ?: return
        if (nativeHandle == 0L) {
            val activity = context.findActivity()
            if (activity == null) {
                Log.e(TAG, "Felrax map needs an Activity context; the view cannot start")
                return
            }
            nativeHandle = nativeCreate(
                context.filesDir.absolutePath,
                resources.displayMetrics.density,
                activity,
            )
        }
        if (nativeHandle == 0L) {
            attachAttempts++
            if (attachAttempts >= MAX_ATTACH_ATTEMPTS) {
                Log.e(
                    TAG,
                    "Unable to start the Felrax map after $attachAttempts attempts; giving up. " +
                        "The native log explains why the map device could not be created.",
                )
                return
            }
            retryHandler.postDelayed(retryRunnable, ATTACH_RETRY_MS)
            return
        }
        nativeSurfaceCreated(nativeHandle, surface)
        nativeSurfaceChanged(nativeHandle, width.coerceAtLeast(1), height.coerceAtLeast(1))
    }

    private external fun nativeCreate(dataDir: String, pixelsPerPoint: Float, activity: Activity): Long
    private external fun nativeSurfaceCreated(handle: Long, surface: android.view.Surface)
    private external fun nativeSurfaceChanged(handle: Long, width: Int, height: Int)
    private external fun nativeSurfaceDestroyed(handle: Long)
    private external fun nativeTouch(handle: Long, action: Int, id: Int, x: Float, y: Float)
    private external fun nativeDestroy(handle: Long)

    companion object {
        private const val TAG = "felrax-map-view"
        private const val ATTACH_RETRY_MS = 100L
        private const val MAX_ATTACH_ATTEMPTS = 50

        init {
            System.loadLibrary("felrax_android")
        }
    }
}

private tailrec fun Context.findActivity(): Activity? = when (this) {
    is Activity -> this
    is ContextWrapper -> baseContext.findActivity()
    else -> null
}

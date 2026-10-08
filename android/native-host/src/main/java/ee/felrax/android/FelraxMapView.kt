package ee.felrax.android

import android.app.Activity
import android.content.Context
import android.content.ContextWrapper
import android.graphics.SurfaceTexture
import android.os.Handler
import android.os.Looper
import android.util.AttributeSet
import android.view.MotionEvent
import android.view.Surface
import android.view.TextureView

class FelraxMapView @JvmOverloads constructor(
    context: Context,
    attrs: AttributeSet? = null,
) : TextureView(context, attrs), TextureView.SurfaceTextureListener {
    private var nativeHandle = 0L
    private var destroyed = false
    private var nativeSurface: Surface? = null
    private val retryHandler = Handler(Looper.getMainLooper())
    private val retryRunnable = Runnable { attachSurface() }

    init {
        surfaceTextureListener = this
        isFocusable = true
        isFocusableInTouchMode = true
    }

    override fun onSurfaceTextureAvailable(surface: SurfaceTexture, width: Int, height: Int) {
        destroyed = false
        nativeSurface = Surface(surface)
        attachSurface(width, height)
    }

    override fun onSurfaceTextureSizeChanged(surface: SurfaceTexture, width: Int, height: Int) {
        nativeHandle.takeIf { it != 0L }?.let { nativeSurfaceChanged(it, width, height) }
    }

    override fun onSurfaceTextureDestroyed(surface: SurfaceTexture): Boolean {
        destroyed = true
        retryHandler.removeCallbacks(retryRunnable)
        nativeHandle.takeIf { it != 0L }?.let { nativeSurfaceDestroyed(it) }
        nativeSurface?.release()
        nativeSurface = null
        return true
    }

    override fun onSurfaceTextureUpdated(surface: SurfaceTexture) = Unit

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
        nativeSurface?.release()
        nativeSurface = null
    }

    private fun attachSurface(width: Int = this.width, height: Int = this.height) {
        if (destroyed || nativeSurface == null) return
        if (nativeHandle == 0L) {
            nativeHandle = nativeCreate(
                context.filesDir.absolutePath,
                resources.displayMetrics.density,
                context.findActivity() ?: return,
            )
        }
        if (nativeHandle == 0L) {
            retryHandler.postDelayed(retryRunnable, 100L)
            return
        }
        val surface = nativeSurface ?: return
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

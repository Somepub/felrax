package ee.felrax.android

import android.graphics.SurfaceTexture
import android.media.MediaCodec
import android.media.MediaCodecInfo
import android.media.MediaFormat
import android.opengl.EGL14
import android.opengl.EGLConfig
import android.opengl.EGLContext
import android.opengl.EGLDisplay
import android.opengl.EGLSurface
import android.opengl.GLES20
import android.opengl.GLES11Ext
import android.opengl.Matrix
import android.util.Log
import android.view.Surface
import androidx.annotation.Keep
import java.nio.ByteBuffer
import java.nio.ByteOrder

@Keep
object HardwareDecoder {
    private const val TAG = "felrax-hwdec"

    private data class EglCtx(
        val display: EGLDisplay,
        var surface: EGLSurface,
        val surfaceTexture: SurfaceTexture,
        val context: EGLContext,
        val texName: Int,
    )

    private data class Session(
        val codec: MediaCodec,
        val egl: EglCtx,
        var width: Int = 0,
        var height: Int = 0,
    )

    private val sessions = HashMap<Long, Session>()
    private var nextId = 1L

    private var sharedDisplay: EGLDisplay? = null
    private var sharedConfig: EGLConfig? = null
    private var sharedContext: EGLContext? = null
    private var shaderProgram: Int = 0
    private var quadVbo: Int = 0
    private val transformMatrix = FloatArray(16)
    private var glReady = false

    private fun ensureGL() {
        if (glReady) return
        val display = EGL14.eglGetDisplay(EGL14.EGL_DEFAULT_DISPLAY)
        val version = IntArray(2)
        EGL14.eglInitialize(display, version, 0, version, 1)

        val cfg = intArrayOf(
            EGL14.EGL_RENDERABLE_TYPE, EGL14.EGL_OPENGL_ES2_BIT,
            EGL14.EGL_SURFACE_TYPE, EGL14.EGL_PBUFFER_BIT,
            EGL14.EGL_RED_SIZE, 8, EGL14.EGL_GREEN_SIZE, 8,
            EGL14.EGL_BLUE_SIZE, 8, EGL14.EGL_ALPHA_SIZE, 8,
            EGL14.EGL_NONE
        )
        val configs = arrayOfNulls<EGLConfig>(1)
        val n = IntArray(1)
        EGL14.eglChooseConfig(display, cfg, 0, configs, 0, 1, n, 0)

        val ctx = intArrayOf(EGL14.EGL_CONTEXT_CLIENT_VERSION, 2, EGL14.EGL_NONE)
        val context = EGL14.eglCreateContext(display, configs[0], EGL14.EGL_NO_CONTEXT, ctx, 0)

        sharedDisplay = display
        sharedConfig = configs[0]
        sharedContext = context
        Matrix.setIdentityM(transformMatrix, 0)
        glReady = true
        Log.i(TAG, "EGL/GLES initialized")
    }

    @JvmStatic
    fun create(width: Int, height: Int): Long {
        ensureGL()

        val texNames = IntArray(1)
        GLES20.glGenTextures(1, texNames, 0)
        val texName = texNames[0]
        GLES20.glBindTexture(GLES11Ext.GL_TEXTURE_EXTERNAL_OES, texName)
        GLES20.glTexParameteri(GLES11Ext.GL_TEXTURE_EXTERNAL_OES, GLES20.GL_TEXTURE_MIN_FILTER, GLES20.GL_LINEAR)
        GLES20.glTexParameteri(GLES11Ext.GL_TEXTURE_EXTERNAL_OES, GLES20.GL_TEXTURE_MAG_FILTER, GLES20.GL_LINEAR)

        val st = SurfaceTexture(texName)
        st.setDefaultBufferSize(width, height)
        val surface = Surface(st)

        val fmt = MediaFormat.createVideoFormat("video/avc", width, height).apply {
            setInteger(MediaFormat.KEY_COLOR_FORMAT, MediaCodecInfo.CodecCapabilities.COLOR_FormatSurface)
        }
        val codec = MediaCodec.createDecoderByType("video/avc")
        codec.configure(fmt, surface, null, 0)
        codec.start()

        val pb = intArrayOf(EGL14.EGL_WIDTH, width, EGL14.EGL_HEIGHT, height, EGL14.EGL_NONE)
        val eglSurface = EGL14.eglCreatePbufferSurface(sharedDisplay, sharedConfig, pb, 0)

        val id = nextId++
        sessions[id] = Session(codec, EglCtx(sharedDisplay!!, eglSurface, st, sharedContext!!, texName), width, height)
        Log.i(TAG, "GPU decoder created id=$id ${width}x${height}")
        return id
    }

    @JvmStatic
    fun pushNal(id: Long, nal: ByteArray): Boolean {
        val session = sessions[id] ?: return false
        try {
            val idx = session.codec.dequeueInputBuffer(50_000)
            if (idx < 0) return false
            val b = session.codec.getInputBuffer(idx) ?: return false
            b.clear(); b.put(nal)
            session.codec.queueInputBuffer(idx, 0, nal.size, 0, 0)
            return true
        } catch (e: Exception) {
            Log.w(TAG, "pushNal: ${e.message}")
            return false
        }
    }

    @JvmStatic
    fun pullFrame(id: Long): ByteArray? {
        val s = sessions[id] ?: return null
        val bi = MediaCodec.BufferInfo()
        try {
            val idx = s.codec.dequeueOutputBuffer(bi, 5_000)
            if (idx < 0) return null
            if (bi.flags and MediaCodec.BUFFER_FLAG_CODEC_CONFIG != 0) {
                s.codec.releaseOutputBuffer(idx, false)
                return null
            }
            EGL14.eglMakeCurrent(s.egl.display, s.egl.surface, s.egl.surface, s.egl.context)
            s.codec.releaseOutputBuffer(idx, true)
            s.egl.surfaceTexture.updateTexImage()
            s.egl.surfaceTexture.getTransformMatrix(transformMatrix)
            val oldWidth = s.width
            val oldHeight = s.height
            try {
                val out = s.codec.outputFormat
                if (out.containsKey(MediaFormat.KEY_WIDTH)) {
                    s.width = out.getInteger(MediaFormat.KEY_WIDTH)
                    s.height = out.getInteger(MediaFormat.KEY_HEIGHT)
                }
            } catch (_: Exception) {}
            if (s.width <= 0 || s.height <= 0 || s.width > 1920 || s.height > 1080) {
                EGL14.eglMakeCurrent(
                    s.egl.display,
                    EGL14.EGL_NO_SURFACE,
                    EGL14.EGL_NO_SURFACE,
                    EGL14.EGL_NO_CONTEXT,
                )
                return null
            }
            if (s.width != oldWidth || s.height != oldHeight) {
                s.egl.surfaceTexture.setDefaultBufferSize(s.width, s.height)
                if (!resizePbuffer(s.egl, s.width, s.height)) return null
            }
            val rgba = renderFrame(s.egl, s.width, s.height)
            EGL14.eglMakeCurrent(s.egl.display, EGL14.EGL_NO_SURFACE, EGL14.EGL_NO_SURFACE, EGL14.EGL_NO_CONTEXT)
            if (rgba == null) return null
            val result = ByteArray(8 + rgba.size)
            val buf = ByteBuffer.wrap(result)
            buf.putInt(s.width)
            buf.putInt(s.height)
            System.arraycopy(rgba, 0, result, 8, rgba.size)
            return result
        } catch (e: Exception) {
            Log.w(TAG, "pullFrame: ${e.message}")
            return null
        }
    }

    @JvmStatic
    fun release(id: Long) {
        val s = sessions.remove(id) ?: return
        try { s.codec.stop() } catch (_: Exception) {}
        try { s.codec.release() } catch (_: Exception) {}
        try { s.egl.surfaceTexture.release() } catch (_: Exception) {}
        EGL14.eglDestroySurface(s.egl.display, s.egl.surface)
        Log.i(TAG, "GPU decoder released id=$id")
    }

    private fun renderFrame(egl: EglCtx, width: Int, height: Int): ByteArray? {
        if (shaderProgram == 0) {
            shaderProgram = buildShader()
            quadVbo = createQuad()
        }

        GLES20.glViewport(0, 0, width, height)
        GLES20.glClearColor(0f, 0f, 0f, 1f)
        GLES20.glClear(GLES20.GL_COLOR_BUFFER_BIT)
        GLES20.glUseProgram(shaderProgram)

        val uTex = GLES20.glGetUniformLocation(shaderProgram, "uTexture")
        val uMatrix = GLES20.glGetUniformLocation(shaderProgram, "uTransform")
        GLES20.glUniform1i(uTex, 0)
        GLES20.glUniformMatrix4fv(uMatrix, 1, false, transformMatrix, 0)

        GLES20.glActiveTexture(GLES20.GL_TEXTURE0)
        GLES20.glBindTexture(GLES11Ext.GL_TEXTURE_EXTERNAL_OES, egl.texName)
        GLES20.glBindBuffer(GLES20.GL_ARRAY_BUFFER, quadVbo)
        val aPos = GLES20.glGetAttribLocation(shaderProgram, "aPos")
        val aTex = GLES20.glGetAttribLocation(shaderProgram, "aTex")
        GLES20.glEnableVertexAttribArray(aPos)
        GLES20.glVertexAttribPointer(aPos, 2, GLES20.GL_FLOAT, false, 16, 0)
        GLES20.glEnableVertexAttribArray(aTex)
        GLES20.glVertexAttribPointer(aTex, 2, GLES20.GL_FLOAT, false, 16, 8)
        GLES20.glDrawArrays(GLES20.GL_TRIANGLE_STRIP, 0, 4)
        GLES20.glDisableVertexAttribArray(aPos)
        GLES20.glDisableVertexAttribArray(aTex)

        val buf = ByteBuffer.allocateDirect(width * height * 4).order(ByteOrder.nativeOrder())
        GLES20.glReadPixels(0, 0, width, height, GLES20.GL_RGBA, GLES20.GL_UNSIGNED_BYTE, buf)
        val rgba = ByteArray(buf.remaining())
        buf.get(rgba)

        return rgba
    }

    private fun resizePbuffer(egl: EglCtx, width: Int, height: Int): Boolean {
        val attrs = intArrayOf(
            EGL14.EGL_WIDTH, width,
            EGL14.EGL_HEIGHT, height,
            EGL14.EGL_NONE,
        )
        val replacement = EGL14.eglCreatePbufferSurface(egl.display, sharedConfig, attrs, 0)
        if (replacement == null || replacement == EGL14.EGL_NO_SURFACE) {
            Log.w(TAG, "Unable to resize decoder surface to ${width}x$height")
            return false
        }
        val previous = egl.surface
        egl.surface = replacement
        val current = EGL14.eglMakeCurrent(egl.display, replacement, replacement, egl.context)
        EGL14.eglDestroySurface(egl.display, previous)
        if (!current) {
            Log.w(TAG, "Unable to activate resized decoder surface")
            return false
        }
        return true
    }

    private fun buildShader(): Int {
        val vert = """
            attribute vec4 aPos; attribute vec2 aTex;
            varying vec2 vTex; void main() {
                vTex = aTex; gl_Position = aPos;
            }
        """
        val frag = """
            #extension GL_OES_EGL_image_external : require
            precision mediump float;
            varying vec2 vTex;
            uniform samplerExternalOES uTexture;
            uniform mat4 uTransform;
            void main() {
                vec2 uv = (uTransform * vec4(vTex, 0.0, 1.0)).xy;
                gl_FragColor = texture2D(uTexture, uv);
            }
        """
        return compileShader(vert, frag)
    }

    private fun compileShader(vertSrc: String, fragSrc: String): Int {
        fun compile(type: Int, src: String): Int {
            val s = GLES20.glCreateShader(type)
            GLES20.glShaderSource(s, src)
            GLES20.glCompileShader(s)
            val ok = IntArray(1)
            GLES20.glGetShaderiv(s, GLES20.GL_COMPILE_STATUS, ok, 0)
            if (ok[0] == 0) {
                Log.e(TAG, "Shader compile error: ${GLES20.glGetShaderInfoLog(s)}")
                GLES20.glDeleteShader(s)
                return 0
            }
            return s
        }
        val vs = compile(GLES20.GL_VERTEX_SHADER, vertSrc)
        val fs = compile(GLES20.GL_FRAGMENT_SHADER, fragSrc)
        val p = GLES20.glCreateProgram()
        GLES20.glAttachShader(p, vs); GLES20.glAttachShader(p, fs)
        GLES20.glLinkProgram(p)
        GLES20.glDeleteShader(vs); GLES20.glDeleteShader(fs)
        return p
    }

    private fun createQuad(): Int {
        val verts = floatArrayOf(
            -1f,  1f, 0f, 0f,
            -1f, -1f, 0f, 1f,
             1f,  1f, 1f, 0f,
             1f, -1f, 1f, 1f,
        )
        val buf = ByteBuffer.allocateDirect(verts.size * 4).order(ByteOrder.nativeOrder()).asFloatBuffer()
        buf.put(verts).flip()
        val vbos = IntArray(1)
        GLES20.glGenBuffers(1, vbos, 0)
        GLES20.glBindBuffer(GLES20.GL_ARRAY_BUFFER, vbos[0])
        GLES20.glBufferData(GLES20.GL_ARRAY_BUFFER, verts.size * 4, buf, GLES20.GL_STATIC_DRAW)
        return vbos[0]
    }
}

package app.felrax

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
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicLong

@Keep
object HardwareDecoder {
    private const val TAG = "felrax-hwdec"

    private data class EglCtx(
        val display: EGLDisplay,
        var surface: EGLSurface,
        val surfaceTexture: SurfaceTexture,
        val codecSurface: Surface,
        val context: EGLContext,
        val texName: Int,
    )

    private data class Session(
        val id: Long,
        val codec: MediaCodec,
        val egl: EglCtx,
        val lock: Any = Any(),
        var width: Int = 0,
        var height: Int = 0,
        var nextPtsUs: Long = 0L,
        var failed: Boolean = false,
        var released: Boolean = false,
        var failureLogged: Boolean = false,
    )

    private val sessions = ConcurrentHashMap<Long, Session>()
    private val failedDecoderNames = ConcurrentHashMap.newKeySet<String>()
    private val glLock = Any()
    private val nextId = AtomicLong(1L)

    private var sharedDisplay: EGLDisplay? = null
    private var sharedConfig: EGLConfig? = null
    private var sharedContext: EGLContext? = null
    private var shaderProgram: Int = 0
    private var quadVbo: Int = 0
    private val transformMatrix = FloatArray(16)
    private var glReady = false

    private fun ensureGL() = synchronized(glLock) {
        if (glReady) return@synchronized
        val display = EGL14.eglGetDisplay(EGL14.EGL_DEFAULT_DISPLAY)
        if (display == EGL14.EGL_NO_DISPLAY) {
            throw IllegalStateException("Unable to get the EGL display")
        }
        val version = IntArray(2)
        if (!EGL14.eglInitialize(display, version, 0, version, 1)) {
            throw IllegalStateException("Unable to initialize EGL")
        }

        val cfg = intArrayOf(
            EGL14.EGL_RENDERABLE_TYPE, EGL14.EGL_OPENGL_ES2_BIT,
            EGL14.EGL_SURFACE_TYPE, EGL14.EGL_PBUFFER_BIT,
            EGL14.EGL_RED_SIZE, 8, EGL14.EGL_GREEN_SIZE, 8,
            EGL14.EGL_BLUE_SIZE, 8, EGL14.EGL_ALPHA_SIZE, 8,
            EGL14.EGL_NONE
        )
        val configs = arrayOfNulls<EGLConfig>(1)
        val n = IntArray(1)
        if (!EGL14.eglChooseConfig(display, cfg, 0, configs, 0, 1, n, 0) || n[0] == 0) {
            throw IllegalStateException("Unable to choose an EGL config")
        }
        val config = configs[0] ?: throw IllegalStateException("EGL returned no config")

        val ctx = intArrayOf(EGL14.EGL_CONTEXT_CLIENT_VERSION, 2, EGL14.EGL_NONE)
        val context = EGL14.eglCreateContext(display, config, EGL14.EGL_NO_CONTEXT, ctx, 0)
        if (context == EGL14.EGL_NO_CONTEXT) {
            throw IllegalStateException("Unable to create the EGL context")
        }

        sharedDisplay = display
        sharedConfig = config
        sharedContext = context
        Matrix.setIdentityM(transformMatrix, 0)
        glReady = true
        Log.i(TAG, "EGL/GLES initialized")
    }

    @JvmStatic
    fun create(width: Int, height: Int, codecValue: Int): Long {
        val videoCodec = VideoCodec.entries.getOrElse(codecValue) { VideoCodec.VP8 }
        val mime = AndroidVideoCodecs.mime(videoCodec)
        val candidates = AndroidVideoCodecs.decoders(videoCodec)
            .filterNot { it.name in failedDecoderNames }
        if (candidates.isEmpty()) {
            throw IllegalStateException("No $videoCodec decoder is available on this device.")
        }
        ensureGL()

        val egl = synchronized(glLock) {
            val display = checkNotNull(sharedDisplay)
            val config = checkNotNull(sharedConfig)
            val context = checkNotNull(sharedContext)
            val pb = intArrayOf(
                EGL14.EGL_WIDTH, width,
                EGL14.EGL_HEIGHT, height,
                EGL14.EGL_NONE,
            )
            val eglSurface = EGL14.eglCreatePbufferSurface(display, config, pb, 0)
            if (eglSurface == EGL14.EGL_NO_SURFACE) {
                throw IllegalStateException("Unable to create the decoder EGL surface")
            }
            if (!EGL14.eglMakeCurrent(display, eglSurface, eglSurface, context)) {
                EGL14.eglDestroySurface(display, eglSurface)
                throw IllegalStateException("Unable to make the decoder EGL context current")
            }

            var texName = 0
            var surfaceTexture: SurfaceTexture? = null
            var codecSurface: Surface? = null
            try {
                val texNames = IntArray(1)
                GLES20.glGenTextures(1, texNames, 0)
                texName = texNames[0]
                if (texName == 0) {
                    throw IllegalStateException("Unable to create the decoder GL texture")
                }
                GLES20.glBindTexture(GLES11Ext.GL_TEXTURE_EXTERNAL_OES, texName)
                GLES20.glTexParameteri(
                    GLES11Ext.GL_TEXTURE_EXTERNAL_OES,
                    GLES20.GL_TEXTURE_MIN_FILTER,
                    GLES20.GL_LINEAR,
                )
                GLES20.glTexParameteri(
                    GLES11Ext.GL_TEXTURE_EXTERNAL_OES,
                    GLES20.GL_TEXTURE_MAG_FILTER,
                    GLES20.GL_LINEAR,
                )
                surfaceTexture = SurfaceTexture(texName).also { it.setDefaultBufferSize(width, height) }
                codecSurface = Surface(surfaceTexture)
                EglCtx(
                    display,
                    eglSurface,
                    checkNotNull(surfaceTexture),
                    checkNotNull(codecSurface),
                    context,
                    texName,
                )
            } catch (error: Throwable) {
                codecSurface?.release()
                surfaceTexture?.release()
                if (texName != 0) GLES20.glDeleteTextures(1, intArrayOf(texName), 0)
                EGL14.eglDestroySurface(display, eglSurface)
                throw error
            } finally {
                EGL14.eglMakeCurrent(
                    display,
                    EGL14.EGL_NO_SURFACE,
                    EGL14.EGL_NO_SURFACE,
                    EGL14.EGL_NO_CONTEXT,
                )
            }
        }

        val fmt = MediaFormat.createVideoFormat(mime, width, height).apply {
            setInteger(MediaFormat.KEY_COLOR_FORMAT, MediaCodecInfo.CodecCapabilities.COLOR_FormatSurface)
        }
        var decoder: MediaCodec? = null
        var codecName: String? = null
        var lastError: Throwable? = null
        for (info in candidates) {
            val candidate = try {
                MediaCodec.createByCodecName(info.name)
            } catch (error: Throwable) {
                lastError = error
                continue
            }
            try {
                candidate.configure(fmt, egl.codecSurface, null, 0)
                candidate.start()
                decoder = candidate
                codecName = info.name
                break
            } catch (error: Throwable) {
                lastError = error
                try { candidate.stop() } catch (_: Exception) {}
                try { candidate.release() } catch (_: Exception) {}
            }
        }
        val configuredCodec = decoder
        if (configuredCodec == null) {
            releaseEgl(egl)
            val details = lastError?.message?.let { ": $it" }.orEmpty()
            throw IllegalStateException("$videoCodec decoder setup failed$details", lastError)
        }

        val id = nextId.getAndIncrement()
        sessions[id] = Session(id, configuredCodec, egl, width, height)
        Log.i(TAG, "MediaCodec decoder created id=$id codec=$codecName ${width}x${height}")
        return id
    }

    @JvmStatic
    fun pushFrame(id: Long, frame: ByteArray): Boolean {
        val session = sessions[id] ?: return false
        return synchronized(session.lock) {
            if (session.released || session.failed) return@synchronized false
            try {
                val idx = session.codec.dequeueInputBuffer(50_000)
                if (idx < 0) return@synchronized false
                val b = session.codec.getInputBuffer(idx) ?: return@synchronized false
                b.clear(); b.put(frame)
                session.codec.queueInputBuffer(idx, 0, frame.size, session.nextPtsUs, 0)
                session.nextPtsUs += 33_333L
                true
            } catch (e: Exception) {
                failSession(session, "pushFrame", e)
                false
            }
        }
    }

    @JvmStatic
    fun pullFrame(id: Long): ByteArray? {
        val s = sessions[id] ?: return null
        return synchronized(s.lock) {
            if (s.released || s.failed) return@synchronized null
            pullFrameLocked(s)
        }
    }

    @JvmStatic
    fun isFailed(id: Long): Boolean {
        val session = sessions[id] ?: return true
        return synchronized(session.lock) { session.released || session.failed }
    }

    @JvmStatic
    fun markFailed(id: Long) {
        val session = sessions[id] ?: return
        synchronized(session.lock) {
            if (!session.released && !session.failed) {
                session.failed = true
                failedDecoderNames.add(session.codec.name)
                if (!session.failureLogged) {
                    session.failureLogged = true
                    Log.w(
                        TAG,
                        "decode watchdog failed id=${session.id} codec=${session.codec.name}; excluding codec because encoded frames produced no output",
                    )
                }
            }
        }
    }

    private fun pullFrameLocked(s: Session): ByteArray? {
        val bi = MediaCodec.BufferInfo()
        try {
            val idx = s.codec.dequeueOutputBuffer(bi, 5_000)
            if (idx < 0) return null
            if (bi.flags and MediaCodec.BUFFER_FLAG_CODEC_CONFIG != 0) {
                s.codec.releaseOutputBuffer(idx, false)
                return null
            }
            synchronized(glLock) {
                if (!EGL14.eglMakeCurrent(s.egl.display, s.egl.surface, s.egl.surface, s.egl.context)) {
                    s.codec.releaseOutputBuffer(idx, false)
                    Log.w(TAG, "Unable to make decoder EGL context current")
                    return null
                }
                try {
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
                        return null
                    }
                    if (s.width != oldWidth || s.height != oldHeight) {
                        s.egl.surfaceTexture.setDefaultBufferSize(s.width, s.height)
                        if (!resizePbuffer(s.egl, s.width, s.height)) return null
                    }
                    val rgba = renderFrame(s.egl, s.width, s.height) ?: return null
                    val result = ByteArray(8 + rgba.size)
                    val buf = ByteBuffer.wrap(result)
                    buf.putInt(s.width)
                    buf.putInt(s.height)
                    System.arraycopy(rgba, 0, result, 8, rgba.size)
                    return result
                } finally {
                    EGL14.eglMakeCurrent(
                        s.egl.display,
                        EGL14.EGL_NO_SURFACE,
                        EGL14.EGL_NO_SURFACE,
                        EGL14.EGL_NO_CONTEXT,
                    )
                }
            }
        } catch (e: Exception) {
            failSession(s, "pullFrame", e)
            return null
        }
    }

    @JvmStatic
    fun release(id: Long) {
        val s = sessions.remove(id) ?: return
        synchronized(s.lock) {
            if (s.released) return
            s.released = true
            try { s.codec.stop() } catch (_: Exception) {}
            try { s.codec.release() } catch (_: Exception) {}
            try { s.egl.codecSurface.release() } catch (_: Exception) {}
            try { s.egl.surfaceTexture.release() } catch (_: Exception) {}
            synchronized(glLock) {
                if (EGL14.eglMakeCurrent(s.egl.display, s.egl.surface, s.egl.surface, s.egl.context)) {
                    GLES20.glDeleteTextures(1, intArrayOf(s.egl.texName), 0)
                    EGL14.eglMakeCurrent(
                        s.egl.display,
                        EGL14.EGL_NO_SURFACE,
                        EGL14.EGL_NO_SURFACE,
                        EGL14.EGL_NO_CONTEXT,
                    )
                }
                EGL14.eglDestroySurface(s.egl.display, s.egl.surface)
            }
        }
        Log.i(TAG, "GPU decoder released id=$id")
    }

    private fun failSession(session: Session, operation: String, error: Exception) {
        session.failed = true
        failedDecoderNames.add(session.codec.name)
        if (!session.failureLogged) {
            session.failureLogged = true
            val codecDetails = if (error is MediaCodec.CodecException) {
                " diagnostic=${error.diagnosticInfo} code=${error.errorCode} transient=${error.isTransient} recoverable=${error.isRecoverable}"
            } else {
                ""
            }
            Log.e(
                TAG,
                "$operation failed id=${session.id} codec=${session.codec.name}; excluding codec and recreating: $error$codecDetails",
                error,
            )
        }
    }

    private fun releaseEgl(egl: EglCtx) {
        synchronized(glLock) {
            egl.codecSurface.release()
            egl.surfaceTexture.release()
            if (EGL14.eglMakeCurrent(egl.display, egl.surface, egl.surface, egl.context)) {
                GLES20.glDeleteTextures(1, intArrayOf(egl.texName), 0)
                EGL14.eglMakeCurrent(
                    egl.display,
                    EGL14.EGL_NO_SURFACE,
                    EGL14.EGL_NO_SURFACE,
                    EGL14.EGL_NO_CONTEXT,
                )
            }
            EGL14.eglDestroySurface(egl.display, egl.surface)
        }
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

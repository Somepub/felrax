package ee.felrax.android

import android.media.MediaCodec
import android.media.MediaFormat
import android.net.wifi.WifiManager
import android.util.Log
import android.view.Surface
import java.io.ByteArrayOutputStream
import java.net.DatagramPacket
import java.net.InetAddress
import java.net.MulticastSocket

/**
 * Receives H.264 RTP/UDP multicast and decodes to a Surface.
 *
 * Key fixes vs. original:
 *  - MulticastLock acquired with setReferenceCounted(false) so it's
 *    guaranteed to stay held for the full session
 *  - setReuseAddress(true) on the socket so multiple apps / restarts can
 *    bind the same port without EADDRINUSE
 *  - Handles Single NAL (1–23), STAP-A (24), and FU-A (28)
 */
class VideoRtpReceiver(
    private val surface: Surface,
    private val multicastGroup: String = CameraRtpSender.MULTICAST_GROUP,
    private val rtpPort: Int = CameraRtpSender.RTP_PORT,
    private val wifiManager: WifiManager,
) {
    private val TAG = "felrax-rtp-rx"

    private var codec: MediaCodec? = null
    private var socket: MulticastSocket? = null
    private var recvThread: Thread? = null
    private var lock: WifiManager.MulticastLock? = null

    @Volatile private var running = false

    // FU-A reassembly
    private var fuBuf: ByteArrayOutputStream? = null

    fun start() {
        running = true

        // Must hold the lock or Android's WiFi driver silently drops multicast
        lock = wifiManager.createMulticastLock("felrax-rtp-recv").also {
            it.setReferenceCounted(false)
            it.acquire()
        }

        codec = MediaCodec.createDecoderByType("video/avc").also {
            it.configure(MediaFormat.createVideoFormat("video/avc", 640, 480), surface, null, 0)
            it.start()
        }

        socket = MulticastSocket(null).also { s ->
            s.reuseAddress = true          // survive app restarts without EADDRINUSE
            s.bind(java.net.InetSocketAddress(rtpPort))
            s.joinGroup(InetAddress.getByName(multicastGroup))
            s.soTimeout = 2000
        }

        recvThread = Thread(::receiveLoop).also { it.name = "rtp-recv"; it.start() }
        Log.i(TAG, "RTP receiver: $multicastGroup:$rtpPort")
    }

    private fun receiveLoop() {
        val buf = ByteArray(2048)
        val pkt = DatagramPacket(buf, buf.size)
        try {
            while (running) {
                try {
                    socket!!.receive(pkt)
                    process(buf, pkt.length)
                } catch (_: java.net.SocketTimeoutException) { /* keep looping */ }
            }
        } catch (_: Exception) {
        } finally {
            lock?.release(); lock = null
        }
    }

    private fun process(data: ByteArray, len: Int) {
        if (len < 13) return
        val ts = ((data[4].toInt() and 0xFF) shl 24) or ((data[5].toInt() and 0xFF) shl 16) or
                 ((data[6].toInt() and 0xFF) shl 8)  or  (data[7].toInt() and 0xFF)
        val nalByte = data[12]
        val nalType = nalByte.toInt() and 0x1F

        when {
            nalType in 1..23 -> {
                val nal = ByteArray(4 + (len - 12)).also {
                    it[3] = 1; data.copyInto(it, 4, 12, len)
                }
                feedNal(nal, ts.toLong())
            }
            nalType == 24 -> { // STAP-A
                var off = 13
                while (off + 2 <= len) {
                    val naluLen = ((data[off].toInt() and 0xFF) shl 8) or (data[off+1].toInt() and 0xFF)
                    off += 2
                    if (off + naluLen > len) break
                    val nal = ByteArray(4 + naluLen).also { it[3] = 1; data.copyInto(it, 4, off, off + naluLen) }
                    feedNal(nal, ts.toLong())
                    off += naluLen
                }
            }
            nalType == 28 -> { // FU-A
                val fuHdr = data[13]
                if (fuHdr.toInt() and 0x80 != 0) { // start
                    fuBuf = ByteArrayOutputStream()
                    val hdr = (nalByte.toInt() and 0xE0 or (fuHdr.toInt() and 0x1F)).toByte()
                    fuBuf!!.write(byteArrayOf(0, 0, 0, 1, hdr))
                }
                fuBuf?.write(data, 14, len - 14)
                if (fuHdr.toInt() and 0x40 != 0) { // end
                    fuBuf?.let { feedNal(it.toByteArray(), ts.toLong()) }
                    fuBuf = null
                }
            }
        }
    }

    private fun feedNal(nal: ByteArray, rtpTs: Long) {
        val c = codec ?: return
        val pts = rtpTs * 1_000_000L / 90_000L
        val inIdx = c.dequeueInputBuffer(10_000L)
        if (inIdx >= 0) {
            c.getInputBuffer(inIdx)!!.also { it.clear(); it.put(nal) }
            c.queueInputBuffer(inIdx, 0, nal.size, pts, 0)
        }
        val info = MediaCodec.BufferInfo()
        while (true) {
            val outIdx = c.dequeueOutputBuffer(info, 0)
            when {
                outIdx >= 0                                     -> c.releaseOutputBuffer(outIdx, true)
                outIdx == MediaCodec.INFO_OUTPUT_FORMAT_CHANGED -> {}
                else                                            -> break
            }
        }
    }

    fun stop() {
        running = false
        try { socket?.close() } catch (_: Exception) {}
        recvThread?.join(2000)
        try { codec?.stop(); codec?.release() } catch (_: Exception) {}
        lock?.release(); lock = null
        Log.i(TAG, "RTP receiver stopped")
    }
}

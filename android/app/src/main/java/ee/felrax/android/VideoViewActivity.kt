package ee.felrax.android

import android.app.Activity
import android.content.Context
import android.content.Intent
import android.net.wifi.WifiManager
import android.os.Bundle
import android.util.Log
import android.view.SurfaceHolder
import android.view.SurfaceView
import android.view.Window
import android.view.WindowManager

class VideoViewActivity : Activity() {

    companion object {
        private const val TAG = "felrax-viewer"

        fun startRtp(
            context: Context,
            multicastGroup: String = CameraRtpSender.MULTICAST_GROUP,
            rtpPort: Int = CameraRtpSender.RTP_PORT,
        ) {
            context.startActivity(
                Intent(context, VideoViewActivity::class.java).apply {
                    addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                    putExtra("mode", "RTP_UDP")
                    putExtra("multicast_group", multicastGroup)
                    putExtra("rtp_port", rtpPort)
                }
            )
        }

        fun startWebRtcBrowser(context: Context, streamUrl: String) {
            context.startActivity(
                Intent(Intent.ACTION_VIEW, android.net.Uri.parse(streamUrl)).apply {
                    addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                }
            )
        }
    }

    private var receiver: VideoRtpReceiver? = null

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        requestWindowFeature(Window.FEATURE_NO_TITLE)
        window.setFlags(
            WindowManager.LayoutParams.FLAG_FULLSCREEN or WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON,
            WindowManager.LayoutParams.FLAG_FULLSCREEN or WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON,
        )

        if (intent.getStringExtra("mode") != "RTP_UDP") { finish(); return }

        val group = intent.getStringExtra("multicast_group") ?: CameraRtpSender.MULTICAST_GROUP
        val port  = intent.getIntExtra("rtp_port", CameraRtpSender.RTP_PORT)
        val wm    = applicationContext.getSystemService(Context.WIFI_SERVICE) as WifiManager

        val sv = SurfaceView(this)
        setContentView(sv)

        sv.holder.addCallback(object : SurfaceHolder.Callback {
            override fun surfaceCreated(holder: SurfaceHolder) {
                receiver = VideoRtpReceiver(
                    surface        = holder.surface,
                    multicastGroup = group,
                    rtpPort        = port,
                    wifiManager    = wm,
                ).also { it.start() }
                Log.i(TAG, "Viewer started: $group:$port")
            }
            override fun surfaceChanged(h: SurfaceHolder, f: Int, w: Int, hh: Int) {}
            override fun surfaceDestroyed(holder: SurfaceHolder) {
                receiver?.stop(); receiver = null
            }
        })
    }

    override fun onDestroy() {
        receiver?.stop()
        super.onDestroy()
    }
}

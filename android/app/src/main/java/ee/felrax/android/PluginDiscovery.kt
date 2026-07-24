package ee.felrax.android

import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.ServiceConnection
import android.content.pm.PackageManager
import android.os.IBinder
import android.util.Log

data class DiscoveredPlugin(
    val packageName: String,
    val serviceName: String,
    val id: String,
    val name: String,
    val version: String
)

object PluginDiscovery {
    private const val TAG = "ee.felrax.android"

    private val connections = mutableMapOf<String, ServiceConnection>()

    @JvmStatic
    fun discover(ctx: Context): Array<DiscoveredPlugin> {
        val pm = ctx.packageManager
        val intent = Intent("ee.felrax.PLUGIN")
        val services = pm.queryIntentServices(intent, PackageManager.GET_META_DATA)

        val out = ArrayList<DiscoveredPlugin>(services.size)
        for (ri in services) {
            val si = ri.serviceInfo ?: continue
            val md = si.metaData ?: continue

            val id = md.getString("felrax.plugin.id") ?: continue
            val name = md.getString("felrax.plugin.name") ?: "Unknown"
            val version = md.getString("felrax.plugin.version") ?: "0.0.0"

            out.add(
                DiscoveredPlugin(
                    packageName = si.packageName,
                    serviceName = si.name,
                    id = id,
                    name = name,
                    version = version
                )
            )
        }

        return out.toTypedArray()
    }

    @JvmStatic
    @Synchronized
    fun start(ctx: Context, packageName: String, serviceName: String): Boolean {
        val key = "$packageName/$serviceName"
        val appCtx = ctx.applicationContext

        if (connections.containsKey(key)) {
            Log.w(TAG, "Plugin already started: $key")
            return true
        }

        val intent = Intent().setClassName(packageName, serviceName)

        val conn = object : ServiceConnection {
            override fun onServiceConnected(name: ComponentName, service: IBinder) {
                Log.d(TAG, "Plugin connected: ${name.packageName}/${name.className}")
            }

            override fun onServiceDisconnected(name: ComponentName) {
                Log.w(TAG, "Plugin disconnected: ${name.packageName}/${name.className}")
                connections.remove(key)
            }
        }

        return try {
            val ok = appCtx.bindService(intent, conn, Context.BIND_AUTO_CREATE)
            if (ok) {
                connections[key] = conn
                Log.d(TAG, "bindService OK: $key")
            } else {
                Log.e(TAG, "bindService FAILED: $key")
            }
            ok
        } catch (t: Throwable) {
            Log.e(TAG, "bindService exception: $key", t)
            false
        }
    }

    @JvmStatic
    @Synchronized
    fun stop(ctx: Context, packageName: String, serviceName: String): Boolean {
        val key = "$packageName/$serviceName"
        val appCtx = ctx.applicationContext
        val conn = connections.remove(key) ?: run {
            Log.w(TAG, "Plugin not running: $key")
            return false
        }

        return try {
            appCtx.unbindService(conn)
            Log.d(TAG, "Plugin unbound: $key")
            true
        } catch (t: Throwable) {
            Log.e(TAG, "unbindService failed: $key", t)
            false
        }
    }

    /** Unbind every plugin during an explicit full application exit. */
    @JvmStatic
    @Synchronized
    fun shutdown(ctx: Context) {
        val appCtx = ctx.applicationContext
        val active = connections.toMap()
        connections.clear()
        active.forEach { (key, conn) ->
            try {
                appCtx.unbindService(conn)
                Log.d(TAG, "Plugin unbound during shutdown: $key")
            } catch (t: Throwable) {
                Log.w(TAG, "Plugin shutdown unbind failed: $key", t)
            }
        }
    }
}

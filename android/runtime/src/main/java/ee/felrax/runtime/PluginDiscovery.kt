package ee.felrax.runtime

import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.ServiceConnection
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.util.Log

data class DiscoveredPlugin(
    val packageName: String,
    val serviceName: String,
    val id: String,
    val name: String,
    val version: String,
    val apiVersion: Int,
    val capabilities: String,
    val development: Boolean
)

object PluginDiscovery {
    private const val TAG = "ee.felrax.android"
    private const val STOPPED = 0
    private const val STARTING = 1
    private const val RUNNING = 2
    private const val CRASHED = 3

    private data class ActivePlugin(
        val pluginId: String,
        val connection: ServiceConnection,
        var state: Int
    )

    private val connections = mutableMapOf<String, ActivePlugin>()
    private val states = mutableMapOf<String, Int>()
    private val desiredRunning = mutableMapOf<String, Boolean>()
    private val restartScheduled = mutableSetOf<String>()

    @JvmStatic
    fun discover(ctx: Context): Array<DiscoveredPlugin> {
        val pm = ctx.packageManager
        val intent = Intent("ee.felrax.PLUGIN")
        val services = pm.queryIntentServices(intent, PackageManager.GET_META_DATA)

        val out = LinkedHashMap<String, DiscoveredPlugin>(services.size)
        for (ri in services) {
            val si = ri.serviceInfo ?: continue
            val md = si.metaData ?: continue

            val id = md.getString("felrax.plugin.id") ?: continue
            val name = md.getString("felrax.plugin.name") ?: "Unknown"
            val version = md.getString("felrax.plugin.version") ?: "0.0.0"
            val capabilities = md.getString("felrax.plugin.capabilities") ?: ""
            val apiVersion = md.getInt("felrax.plugin.apiVersion", 1)
            val development = md.getBoolean("felrax.plugin.development", false)

            val discovered = DiscoveredPlugin(
                    packageName = si.packageName,
                    serviceName = si.name,
                    id = id,
                    name = name,
                    version = version,
                    apiVersion = apiVersion,
                    capabilities = capabilities,
                    development = development
                )
            val current = out[id]
            if (current == null || si.packageName == ctx.packageName) {
                out[id] = discovered
            }
        }

        return out.values.toTypedArray()
    }

    @JvmStatic
    @Synchronized
    fun start(
        ctx: Context,
        packageName: String,
        serviceName: String,
        pluginId: String,
        token: String
    ): Boolean {
        val key = "$packageName/$serviceName"
        val appCtx = ctx.applicationContext
        desiredRunning[key] = true

        if (connections.containsKey(key)) {
            Log.w(TAG, "Plugin already started: $key")
            return true
        }

        states[pluginId] = STARTING

        val intent = Intent()
            .setClassName(packageName, serviceName)
            .putExtra("felrax.plugin.id", pluginId)
            .putExtra("felrax.plugin.token", token)
            .putExtra("felrax.host.package", appCtx.packageName)
            .putExtra("felrax.plugin.foreground", packageName != appCtx.packageName)

        val conn = object : ServiceConnection {
            override fun onServiceConnected(name: ComponentName, service: IBinder) {
                synchronized(this@PluginDiscovery) {
                    val active = connections[key]
                    if (active?.connection !== this) {
                        try {
                            appCtx.unbindService(this)
                        } catch (_: Throwable) {
                        }
                        return
                    }
                    active.state = RUNNING
                    states[pluginId] = RUNNING
                }
                Log.d(TAG, "Plugin connected: ${name.packageName}/${name.className}")
            }

            override fun onServiceDisconnected(name: ComponentName) {
                Log.w(TAG, "Plugin disconnected: ${name.packageName}/${name.className}")
                val disconnected = synchronized(this@PluginDiscovery) {
                    val active = connections[key]
                    if (active?.connection === this) {
                        active.state = STARTING
                        states[pluginId] = STARTING
                        true
                    } else {
                        false
                    }
                }
                if (disconnected) FelraxNative.pluginDisconnected(pluginId)
            }

            override fun onBindingDied(name: ComponentName) {
                Log.e(TAG, "Plugin binding died: ${name.packageName}/${name.className}")
                val disconnected = synchronized(this@PluginDiscovery) {
                    if (connections[key]?.connection === this) {
                        connections.remove(key)
                        states[pluginId] = CRASHED
                        true
                    } else {
                        false
                    }
                }
                if (disconnected) FelraxNative.pluginDisconnected(pluginId)
                try {
                    appCtx.unbindService(this)
                } catch (t: Throwable) {
                    Log.w(TAG, "Failed to release dead plugin binding: $key", t)
                }
                if (disconnected) {
                    scheduleRestart(appCtx, key, packageName, serviceName, pluginId, token)
                }
            }

            override fun onNullBinding(name: ComponentName) {
                Log.e(TAG, "Plugin returned a null binding: ${name.packageName}/${name.className}")
                val disconnected = synchronized(this@PluginDiscovery) {
                    if (connections[key]?.connection === this) {
                        connections.remove(key)
                        states[pluginId] = CRASHED
                        true
                    } else {
                        false
                    }
                }
                if (disconnected) FelraxNative.pluginDisconnected(pluginId)
                try {
                    appCtx.unbindService(this)
                } catch (t: Throwable) {
                    Log.w(TAG, "Failed to release null plugin binding: $key", t)
                }
            }
        }

        return try {
            val ok = appCtx.bindService(intent, conn, Context.BIND_AUTO_CREATE)
            if (ok) {
                connections[key] = ActivePlugin(pluginId, conn, STARTING)
                Log.d(TAG, "bindService OK: $key")
            } else {
                states[pluginId] = CRASHED
                Log.e(TAG, "bindService FAILED: $key")
            }
            ok
        } catch (t: Throwable) {
            states[pluginId] = CRASHED
            Log.e(TAG, "bindService exception: $key", t)
            false
        }
    }

    @JvmStatic
    @Synchronized
    fun stop(ctx: Context, packageName: String, serviceName: String): Boolean {
        val key = "$packageName/$serviceName"
        val appCtx = ctx.applicationContext
        desiredRunning[key] = false
        val active = connections.remove(key) ?: run {
            Log.w(TAG, "Plugin not running: $key")
            return true
        }
        states[active.pluginId] = STOPPED

        return try {
            appCtx.unbindService(active.connection)
            Log.d(TAG, "Plugin unbound: $key")
            true
        } catch (t: Throwable) {
            Log.e(TAG, "unbindService failed: $key", t)
            false
        }
    }

    @JvmStatic
    @Synchronized
    fun status(pluginId: String): Int = states[pluginId] ?: STOPPED

    /** Opens Android's system-owned uninstall confirmation screen. */
    @JvmStatic
    fun uninstall(ctx: Context, packageName: String): Boolean = try {
        val intent = Intent(Intent.ACTION_DELETE, Uri.parse("package:$packageName"))
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        ctx.applicationContext.startActivity(intent)
        true
    } catch (t: Throwable) {
        Log.e(TAG, "Failed to open uninstall flow for $packageName", t)
        false
    }

    /** Unbind every plugin during an explicit full application exit. */
    @JvmStatic
    @Synchronized
    fun shutdown(ctx: Context) {
        val appCtx = ctx.applicationContext
        val active = connections.toMap()
        connections.clear()
        active.forEach { (key, plugin) ->
            desiredRunning[key] = false
            states[plugin.pluginId] = STOPPED
            try {
                appCtx.unbindService(plugin.connection)
                Log.d(TAG, "Plugin unbound during shutdown: $key")
            } catch (t: Throwable) {
                Log.w(TAG, "Plugin shutdown unbind failed: $key", t)
            }
        }
    }

    private fun scheduleRestart(
        context: Context,
        key: String,
        packageName: String,
        serviceName: String,
        pluginId: String,
        token: String,
    ) {
        synchronized(this) {
            if (desiredRunning[key] != true || !restartScheduled.add(key)) return
        }
        Handler(Looper.getMainLooper()).postDelayed({
            synchronized(this) {
                restartScheduled.remove(key)
                if (desiredRunning[key] != true || connections.containsKey(key)) return@postDelayed
            }
            Log.i(TAG, "Rebinding plugin after process death: $key")
            start(context, packageName, serviceName, pluginId, token)
        }, RESTART_DELAY_MS)
    }

    private const val RESTART_DELAY_MS = 1_000L
}

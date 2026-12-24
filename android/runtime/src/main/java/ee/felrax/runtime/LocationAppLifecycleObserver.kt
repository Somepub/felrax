package ee.felrax.runtime

import android.app.Activity
import android.app.ActivityManager
import android.app.Application
import android.content.Context
import android.os.Bundle

internal class LocationAppLifecycleObserver(
    private val onForegroundChanged: (Boolean) -> Unit,
    private val onActivityResumed: (Activity) -> Unit,
) {
    private var callbacks: Application.ActivityLifecycleCallbacks? = null
    private var startedActivities = 0

    fun start(context: Context) {
        if (callbacks != null) return
        val application = context.applicationContext as? Application ?: return
        val observer = object : Application.ActivityLifecycleCallbacks {
            override fun onActivityStarted(activity: Activity) {
                startedActivities++
                if (startedActivities == 1) onForegroundChanged(true)
            }

            override fun onActivityStopped(activity: Activity) {
                startedActivities--
                if (startedActivities <= 0) {
                    startedActivities = 0
                    onForegroundChanged(false)
                }
            }

            override fun onActivityResumed(activity: Activity) =
                this@LocationAppLifecycleObserver.onActivityResumed(activity)

            override fun onActivityCreated(activity: Activity, savedInstanceState: Bundle?) = Unit
            override fun onActivityPaused(activity: Activity) = Unit
            override fun onActivitySaveInstanceState(activity: Activity, outState: Bundle) = Unit
            override fun onActivityDestroyed(activity: Activity) = Unit
        }
        application.registerActivityLifecycleCallbacks(observer)
        callbacks = observer
        seedForegroundState()
    }

    fun stop(context: Context?) {
        val observer = callbacks ?: return
        callbacks = null
        startedActivities = 0
        val application = context as? Application ?: return
        application.unregisterActivityLifecycleCallbacks(observer)
    }

    private fun seedForegroundState() {
        if (startedActivities > 0) return
        val info = ActivityManager.RunningAppProcessInfo()
        ActivityManager.getMyMemoryState(info)
        if (info.importance <= ActivityManager.RunningAppProcessInfo.IMPORTANCE_FOREGROUND) {
            startedActivities = 1
            onForegroundChanged(true)
        }
    }
}

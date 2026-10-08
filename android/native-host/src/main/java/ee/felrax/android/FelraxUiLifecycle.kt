package ee.felrax.android

import android.content.Context
import android.app.ActivityManager
import android.os.Process
import android.os.SystemClock
import android.util.Log
import java.io.File
import java.util.concurrent.atomic.AtomicBoolean

internal object FelraxUiLifecycle {
    enum class Phase {
        STARTING,
        RUNNING,
        DETACHED,
        STOPPING,
    }

    data class State(
        val pid: Int,
        val phase: Phase,
    )

    private const val TAG = "felrax_ui_lifecycle"
    private const val STATE_FILE = "felrax-native-ui.state"
    private const val EXIT_TIMEOUT_MS = 2_000L
    private const val EXIT_POLL_MS = 25L
    private val relaunchInProgress = AtomicBoolean(false)

    fun beginRelaunch(): Boolean = relaunchInProgress.compareAndSet(false, true)

    fun endRelaunch() {
        relaunchInProgress.set(false)
    }

    fun markStarting(context: Context) = write(context, Process.myPid(), Phase.STARTING)

    fun markRunning(context: Context) = write(context, Process.myPid(), Phase.RUNNING)

    fun markStopping(context: Context) = write(context, Process.myPid(), Phase.STOPPING)

    fun markDetached(context: Context) = write(context, Process.myPid(), Phase.DETACHED)

    fun read(context: Context): State? = runCatching {
        val fields = stateFile(context).readText().trim().split(':', limit = 2)
        val pid = fields.getOrNull(0)?.toIntOrNull() ?: return null
        val phase = fields.getOrNull(1)?.let(Phase::valueOf) ?: return null
        State(pid, phase)
    }.getOrNull()

    fun clear(context: Context, expectedPid: Int? = null) {
        val file = stateFile(context)
        if (expectedPid != null && read(context)?.pid != expectedPid) return
        runCatching { file.delete() }
            .onFailure { Log.w(TAG, "Unable to clear native UI lifecycle state", it) }
    }

    fun retireProcess(context: Context, pid: Int): Boolean {
        if (pid <= 0 || pid == Process.myPid()) return false
        if (!isFelraxProcess(context, pid)) return true

        Log.w(TAG, "Retiring stale native UI process pid=$pid")
        Process.killProcess(pid)
        val deadline = SystemClock.uptimeMillis() + EXIT_TIMEOUT_MS
        while (SystemClock.uptimeMillis() < deadline) {
            if (!isFelraxProcess(context, pid)) return true
            SystemClock.sleep(EXIT_POLL_MS)
        }
        return !isFelraxProcess(context, pid)
    }

    fun isFelraxProcess(context: Context, pid: Int): Boolean {
        if (pid <= 0 || pid == Process.myPid() || !processExists(pid)) return false
        val manager = context.getSystemService(Context.ACTIVITY_SERVICE) as ActivityManager
        if (
            manager.runningAppProcesses?.any { process ->
                process.pid == pid && process.processName == context.packageName
            } == true
        ) {
            return true
        }
        return runCatching {
            File("/proc/$pid/cmdline")
                .readText()
                .trimEnd('\u0000') == context.packageName
        }.getOrDefault(false)
    }

    @Synchronized
    private fun write(context: Context, pid: Int, phase: Phase) {
        val file = stateFile(context)
        val temporary = File(file.parentFile, "${file.name}.tmp-$pid")
        runCatching {
            temporary.outputStream().bufferedWriter().use { writer ->
                writer.write("$pid:${phase.name}")
            }
            if (!temporary.renameTo(file)) {
                file.writeText("$pid:${phase.name}")
                temporary.delete()
            }
        }.onFailure { error ->
            temporary.delete()
            Log.w(TAG, "Unable to persist native UI lifecycle state", error)
        }
    }

    private fun stateFile(context: Context): File =
        File(context.noBackupFilesDir, STATE_FILE)

    private fun processExists(pid: Int): Boolean = File("/proc/$pid").exists()
}

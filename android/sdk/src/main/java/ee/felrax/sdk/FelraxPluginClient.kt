package ee.felrax.sdk

import android.util.Base64
import android.util.Log
import org.json.JSONArray
import org.json.JSONObject
import java.util.UUID
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.ExecutorService
import java.util.concurrent.Executors
import java.util.concurrent.RejectedExecutionException
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicLong

class FelraxPluginClient private constructor(
    private val bus: FelraxBusClient,
    val pluginId: String,
    val sessionId: Long,
    val grantedCapabilities: Set<String>
) : AutoCloseable {
    private val sequence = AtomicLong(0)
    private val closed = AtomicBoolean(false)
    private val listeners = CopyOnWriteArrayList<(JSONObject) -> Unit>()
    private val eventExecutor: ExecutorService =
        Executors.newSingleThreadExecutor { runnable ->
            Thread(runnable, "felrax-plugin-events-$pluginId").apply { isDaemon = true }
        }
    private val eventSubscription: AutoCloseable

    init {
        eventSubscription = bus.subscribePluginEvents(sessionId) { json ->
            if (!closed.get()) {
                try {
                    eventExecutor.execute { receiveEvent(json) }
                } catch (_: RejectedExecutionException) {
                }
            }
        }
    }

    fun addEventListener(listener: (JSONObject) -> Unit) {
        listeners.add(listener)
    }

    fun removeEventListener(listener: (JSONObject) -> Unit) {
        listeners.remove(listener)
    }

    @Synchronized
    fun request(type: String, values: JSONObject = JSONObject()): JSONObject {
        check(!closed.get()) { "Felrax plugin session is closed" }
        val request = JSONObject(values.toString())
            .put("requestId", "$pluginId-${sequence.incrementAndGet()}")
            .put("sessionId", sessionId)
            .put("type", type)
        val response = JSONObject(bus.pluginRequest(request.toString()))
        if (!response.optBoolean("ok")) {
            val error = response.optJSONObject("error")
            throw FelraxPluginException(
                error?.optString("code") ?: "pluginRequestFailed",
                error?.optString("message") ?: "Felrax plugin request failed"
            )
        }
        return response.optJSONObject("result") ?: JSONObject()
    }

    fun subscribe(
        groups: Boolean = false,
        mapObjects: Boolean = false,
        network: Boolean = false,
        presence: Boolean = false,
        discovery: Boolean = false,
        includeSnapshot: Boolean = true
    ): JSONObject = request(
        "subscribe",
        JSONObject()
            .put("groups", groups)
            .put("mapObjects", mapObjects)
            .put("network", network)
            .put("presence", presence)
            .put("discovery", discovery)
            .put("includeSnapshot", includeSnapshot)
    )

    fun listGroups(): JSONArray = request("listGroups").getJSONArray("groups")
    fun heartbeat(): Long = request("heartbeat").getLong("serverTime")
    fun createGroup(name: String): JSONObject =
        request("createGroup", JSONObject().put("name", name))
            .getJSONObject("group")
    fun updateGroup(id: String, changes: JSONObject): JSONObject =
        request("updateGroup", JSONObject(changes.toString()).put("id", id)).getJSONObject("group")
    fun removeGroup(id: String) { request("removeGroup", JSONObject().put("id", id)) }
    fun listGroupMembers(id: String): JSONArray =
        request("listGroupMembers", JSONObject().put("id", id)).getJSONArray("members")
    fun removeGroupMember(id: String, deviceId: String): JSONObject =
        request("removeGroupMember", JSONObject().put("id", id).put("deviceId", deviceId))
    fun setGroupMemberRole(id: String, deviceId: String, role: String): JSONObject =
        request("setGroupMemberRole", JSONObject().put("id", id).put("deviceId", deviceId).put("role", role))
    fun listNearbyDevices(): JSONArray = request("listNearbyDevices").getJSONArray("devices")
    fun stageNearbyInvite(requestValue: JSONObject) {
        request("stageNearbyInvite", JSONObject().put("request", requestValue))
    }
    fun acceptNearbyInvite(invite: JSONObject): JSONObject =
        request("acceptNearbyInvite", JSONObject().put("request", invite))
            .getJSONObject("group")
    fun listGroupPresence(id: String): JSONArray =
        request("listGroupPresence", JSONObject().put("id", id)).getJSONArray("presence")
    fun observeGroupPresence(presence: JSONObject) {
        request("observeGroupPresence", JSONObject().put("presence", presence))
    }

    fun listDroneFeeds(): JSONArray = request("listDroneFeeds").getJSONArray("feeds")

    fun upsertDroneFeed(feed: JSONObject) {
        request("upsertDroneFeed", JSONObject().put("feed", feed))
    }

    fun removeDroneFeed(id: String) {
        request("removeDroneFeed", JSONObject().put("id", id))
    }

    fun syncDroneFeeds(feeds: JSONArray) {
        request("syncDroneFeeds", JSONObject().put("feeds", feeds))
    }

    fun listMapTasks(externalReference: String? = null): JSONArray =
        request("listMapTasks", JSONObject().apply {
            externalReference?.let { put("externalReference", it) }
        }).getJSONArray("tasks")

    fun createMapTask(task: JSONObject): JSONObject =
        request("createMapTask", JSONObject().put("task", task)).getJSONObject("task")

    fun getMapTask(id: String): JSONObject =
        request("getMapTask", JSONObject().put("id", id)).getJSONObject("task")

    fun updateMapTask(task: JSONObject): JSONObject =
        request("updateMapTask", JSONObject().put("task", task)).getJSONObject("task")

    fun removeMapTask(id: String, expectedRevision: Long) {
        request("removeMapTask", JSONObject().put("id", id).put("expectedRevision", expectedRevision))
    }

    fun publishMapTask(id: String, groups: List<String>, expectedRevision: Long): JSONObject =
        request("publishMapTask", JSONObject().apply {
            put("id", id)
            put("groups", JSONArray(groups))
            put("expectedRevision", expectedRevision)
        }).getJSONObject("task")

    fun openMapTasks(externalReference: String? = null, mode: String = "browse") {
        request("openMapTasks", JSONObject().apply {
            externalReference?.let { put("externalReference", it) }
            put("mode", mode)
        })
    }

    fun listMapObjects(): JSONArray = request("listMapObjects").getJSONArray("objects")
    fun createMapObject(objectValue: JSONObject, persistent: Boolean = false): JSONObject =
        request(
            "createMapObject",
            JSONObject()
                .put("object", objectValue)
                .put("persistence", if (persistent) "persistent" else "session")
        ).getJSONObject("object")
    fun updateMapObject(objectValue: JSONObject, expectedRevision: Long? = null): JSONObject {
        val values = JSONObject().put("object", objectValue)
        expectedRevision?.let { values.put("expectedRevision", it) }
        return request("updateMapObject", values).getJSONObject("object")
    }
    fun removeMapObject(id: String, expectedRevision: Long? = null) {
        val values = JSONObject().put("id", id)
        expectedRevision?.let { values.put("expectedRevision", it) }
        request("removeMapObject", values)
    }

    fun publishMapObject(id: String, groups: Collection<String>): String =
        request(
            "publishMapObject",
            JSONObject().put("id", id).put("groups", JSONArray(groups))
        ).getString("operationId")

    fun sendNetworkEnvelope(bytes: ByteArray, source: String): ByteArray {
        val result = request(
            "sendNetworkEnvelope",
            JSONObject()
                .put("dataBase64", Base64.encodeToString(bytes, Base64.NO_WRAP))
                .put("source", source)
        )
        return Base64.decode(result.getString("dataBase64"), Base64.NO_WRAP)
    }

    private fun receiveEvent(json: String) {
        val event = try {
            JSONObject(json)
        } catch (t: Throwable) {
            Log.w(TAG, "Ignoring malformed plugin event", t)
            return
        }
        listeners.forEach { listener ->
            try {
                listener(event)
            } catch (t: Throwable) {
                Log.w(TAG, "Plugin event listener failed", t)
            }
        }
    }

    override fun close() {
        if (!closed.compareAndSet(false, true)) return
        eventSubscription.close()
        try { requestBeforeClose("disconnect") } catch (_: Throwable) {}
        eventExecutor.shutdownNow()
    }

    private fun requestBeforeClose(type: String) {
        val request = JSONObject()
            .put("requestId", "$pluginId-close")
            .put("sessionId", sessionId)
            .put("type", type)
        bus.pluginRequest(request.toString())
    }

    companion object {
        private const val TAG = "felrax-sdk"

        fun connect(
            bus: FelraxBusClient,
            pluginId: String,
            capabilities: Collection<String>,
            token: String? = null
        ): FelraxPluginClient {
            val request = JSONObject()
                .put("requestId", UUID.randomUUID().toString())
                .put("type", "connect")
                .put("pluginId", pluginId)
                .put("apiVersion", 1)
                .put("capabilities", JSONArray(capabilities))
            token?.let { request.put("token", it) }
            val responseText = bus.pluginRequest(request.toString())
            if (responseText.isBlank()) {
                throw FelraxPluginException(
                    "runtimeUnavailable",
                    "Felrax runtime returned an empty Plugin API response",
                )
            }
            val response = JSONObject(responseText)
            if (!response.optBoolean("ok")) {
                val error = response.optJSONObject("error")
                throw FelraxPluginException(
                    error?.optString("code") ?: "pluginConnectFailed",
                    error?.optString("message") ?: "Felrax plugin connection failed"
                )
            }
            val result = response.getJSONObject("result")
            val granted = result.getJSONArray("grantedCapabilities")
            return FelraxPluginClient(
                bus,
                pluginId,
                response.getLong("sessionId"),
                (0 until granted.length()).map(granted::getString).toSet()
            )
        }
    }
}

class FelraxPluginException(val code: String, message: String) : RuntimeException(message)

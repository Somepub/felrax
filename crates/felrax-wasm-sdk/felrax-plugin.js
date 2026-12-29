export class FelraxPlugin extends EventTarget {
  static async connect(manifest, host = null, localClient = null) {
    const raw = host
      ? await HostedPluginClient.connect(host, manifest)
      : localClient?.connect(manifest);
    if (!raw) throw new Error("Felrax local plugin client is unavailable");
    const plugin = new FelraxPlugin(raw);
    plugin.startEvents();
    return plugin;
  }

  constructor(raw) {
    super();
    this.raw = raw;
    this.closed = false;
    this.timer = null;
  }

  get sessionId() { return this.raw.sessionId; }

  async request(type, values = {}) {
    const response = await this.raw.request({ type, ...values });
    if (!response.ok) {
      const error = new Error(response.error?.message || "Felrax plugin request failed");
      error.code = response.error?.code;
      throw error;
    }
    return response.result;
  }

  subscribe(options = {}) {
    return this.request("subscribe", {
      groups: Boolean(options.groups),
      mapObjects: Boolean(options.mapObjects),
      network: Boolean(options.network),
      presence: Boolean(options.presence),
      discovery: Boolean(options.discovery),
      includeSnapshot: options.includeSnapshot !== false,
    });
  }

  listGroups() { return this.request("listGroups"); }
  getUiSnapshot() { return this.request("getUiSnapshot"); }
  sendChatMessage(toUid, text) {
    return this.request("sendChatMessage", { toUid, text });
  }
  clearLocalMapObjects() { return this.request("clearLocalMapObjects"); }
  clearNetworkMonitor() { return this.request("clearNetworkMonitor"); }
  refreshManagedPlugins() { return this.request("refreshManagedPlugins"); }
  setManagedPluginEnabled(pluginId, enabled) {
    return this.request("setManagedPluginEnabled", { pluginId, enabled });
  }
  uninstallManagedPlugin(pluginId) {
    return this.request("uninstallManagedPlugin", { pluginId });
  }
  heartbeat() { return this.request("heartbeat"); }
  createGroup(name) { return this.request("createGroup", { name }); }
  updateGroup(id, changes) { return this.request("updateGroup", { id, ...changes }); }
  removeGroup(id) { return this.request("removeGroup", { id }); }
  listGroupMembers(id) { return this.request("listGroupMembers", { id }); }
  removeGroupMember(id, deviceId) {
    return this.request("removeGroupMember", { id, deviceId });
  }
  setGroupMemberRole(id, deviceId, role) {
    return this.request("setGroupMemberRole", { id, deviceId, role });
  }
  listNearbyDevices() { return this.request("listNearbyDevices"); }
  createDiscoveryAnnouncement(discoveryId, expiresAt, capabilities = [], displayName = undefined) {
    return this.request("createDiscoveryAnnouncement", {
      discoveryId, expiresAt, capabilities, displayName,
    });
  }
  announceNearbyDevice(device) { return this.request("announceNearbyDevice", { device }); }
  removeNearbyDevice(discoveryId) {
    return this.request("removeNearbyDevice", { discoveryId });
  }
  acceptNearbyInvite(request) {
    return this.request("acceptNearbyInvite", { request });
  }
  stageNearbyInvite(request) {
    return this.request("stageNearbyInvite", { request });
  }
  listGroupPresence(id) { return this.request("listGroupPresence", { id }); }
  createGroupPresence(id, appVersion, capabilities = [], ttlSecs = 90) {
    return this.request("createGroupPresence", { id, appVersion, capabilities, ttlSecs });
  }
  observeGroupPresence(presence) {
    return this.request("observeGroupPresence", { presence });
  }

  createMapTask(task) { return this.request("createMapTask", { task }); }
  getMapTask(id) { return this.request("getMapTask", { id }); }
  updateMapTask(task) { return this.request("updateMapTask", { task }); }
  removeMapTask(id, expectedRevision) {
    return this.request("removeMapTask", { id, expectedRevision });
  }
  publishMapTask(id, groups, expectedRevision) {
    return this.request("publishMapTask", { id, groups, expectedRevision });
  }
  listMapTasks(externalReference = undefined) {
    return this.request("listMapTasks", { externalReference });
  }
  openMapTasks(externalReference = undefined, mode = "browse") {
    return this.request("openMapTasks", { externalReference, mode });
  }
  listMapObjects() { return this.request("listMapObjects"); }
  createMapObject(object, persistence = "session") {
    return this.request("createMapObject", { object, persistence });
  }
  updateMapObject(object, expectedRevision = undefined) {
    return this.request("updateMapObject", { object, expectedRevision });
  }
  removeMapObject(id, expectedRevision = undefined) {
    return this.request("removeMapObject", { id, expectedRevision });
  }
  async publishMapObject(id, groups) {
    const result = await this.request("publishMapObject", { id, groups });
    return result.operationId;
  }

  async sendNetworkEnvelope(bytes, source = "stream") {
    const view = bytes instanceof Uint8Array ? bytes : new Uint8Array(bytes);
    let binary = "";
    for (const byte of view) binary += String.fromCharCode(byte);
    const result = await this.request("sendNetworkEnvelope", { dataBase64: btoa(binary), source });
    const ack = atob(result.dataBase64);
    return Uint8Array.from(ack, character => character.charCodeAt(0));
  }

  startEvents(intervalMs = 16) {
    if (this.timer !== null) return;
    if (typeof this.raw.subscribeEvents === "function") {
      this.timer = this.raw.subscribeEvents(envelope => this.emit(envelope));
      return;
    }
    this.timer = setInterval(() => {
      while (!this.closed) {
        const envelope = this.raw.pollEvent();
        if (envelope == null) break;
        this.emit(envelope);
      }
    }, intervalMs);
  }

  emit(envelope) {
    this.dispatchEvent(new CustomEvent("event", { detail: envelope }));
    this.dispatchEvent(new CustomEvent(envelope.type, { detail: envelope }));
  }

  close() {
    this.closed = true;
    if (typeof this.timer === "function") this.timer();
    else if (this.timer !== null) clearInterval(this.timer);
    this.timer = null;
    this.raw.close();
  }
}

class HostedPluginClient {
  static async connect(host, manifest) {
    const requestId = crypto.randomUUID();
    const response = await host.request({
      requestId,
      type: "connect",
      pluginId: manifest.id,
      apiVersion: 1,
      capabilities: manifest.capabilities ?? [],
    });
    if (!response.ok) throw responseError(response);
    return new HostedPluginClient(host, response.sessionId);
  }

  constructor(host, sessionId) {
    this.host = host;
    this.sessionId = sessionId;
    this.counter = 0;
  }

  async request(command) {
    return this.host.request({
      ...command,
      requestId: `web-${++this.counter}`,
      sessionId: this.sessionId,
    });
  }

  subscribeEvents(listener) {
    return this.host.subscribe(this.sessionId, listener);
  }

  close() {
    void this.request({ type: "disconnect" });
  }
}

function responseError(response) {
  const error = new Error(response.error?.message || "Felrax plugin request failed");
  error.code = response.error?.code;
  return error;
}

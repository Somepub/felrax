import { FelraxPluginClient } from "./pkg/felrax_wasm_sdk.js";

export class FelraxPlugin extends EventTarget {
  static async connect(manifest) {
    const raw = FelraxPluginClient.connect(manifest);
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
    const response = this.raw.request({ type, ...values });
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
  heartbeat() { return this.request("heartbeat"); }
  createGroup(name) { return this.request("createGroup", { name }); }
  updateGroup(id, changes) { return this.request("updateGroup", { id, ...changes }); }
  removeGroup(id) { return this.request("removeGroup", { id }); }
  rotateGroupTrafficKey(id) { return this.request("rotateGroupTrafficKey", { id }); }
  listGroupMembers(id) { return this.request("listGroupMembers", { id }); }
  removeGroupMember(id, deviceId) {
    return this.request("removeGroupMember", { id, deviceId });
  }
  setGroupMemberRole(id, deviceId, role) {
    return this.request("setGroupMemberRole", { id, deviceId, role });
  }
  listPendingGroupKeyPackages(id) {
    return this.request("listPendingGroupKeyPackages", { id });
  }
  applyGroupKeyPackage(id, keyPackage) {
    return this.request("applyGroupKeyPackage", { id, package: keyPackage });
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
  acceptNearbyInvite(encryptedInvite) {
    return this.request("acceptNearbyInvite", { encryptedInvite });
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

  async sendNetworkEnvelope(bytes) {
    const view = bytes instanceof Uint8Array ? bytes : new Uint8Array(bytes);
    let binary = "";
    for (const byte of view) binary += String.fromCharCode(byte);
    const result = await this.request("sendNetworkEnvelope", { dataBase64: btoa(binary) });
    const ack = atob(result.dataBase64);
    return Uint8Array.from(ack, character => character.charCodeAt(0));
  }

  startEvents(intervalMs = 16) {
    if (this.timer !== null) return;
    this.timer = setInterval(() => {
      while (!this.closed) {
        const envelope = this.raw.pollEvent();
        if (envelope == null) break;
        this.dispatchEvent(new CustomEvent("event", { detail: envelope }));
        this.dispatchEvent(new CustomEvent(envelope.type, { detail: envelope }));
      }
    }, intervalMs);
  }

  close() {
    this.closed = true;
    if (this.timer !== null) clearInterval(this.timer);
    this.timer = null;
    this.raw.close();
  }
}

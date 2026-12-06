import { detectFelraxHost } from "./felrax-host.js";
import { createFelraxWebSocketTransport } from "./felrax-websocket-transport.js";

const DEFAULT_MANIFEST = {
  id: "felrax.internal.webview",
  capabilities: [
    "groups.read",
    "groups.create",
    "groups.settings.write",
    "groups.credentials.write",
    "groups.delete",
    "groups.members.read",
    "groups.members.manage",
    "groups.presence",
    "discovery.nearby",
    "location.write",
    "map.objects.read",
    "map.objects.write.own",
    "map.objects.write.any",
    "map.objects.publish",
    "web.ui",
  ],
};

export async function startFelraxRuntime(options = {}) {
  const host = options.host === undefined ? detectFelraxHost() : options.host;
  const manifest = options.manifest ?? DEFAULT_MANIFEST;
  if (host) {
    const { FelraxPlugin } = await import("./felrax-plugin.js");
    const plugin = await FelraxPlugin.connect(manifest, host);
    const wasm = options.wasm;
    if (wasm && options.startMap !== false) {
      const initialSnapshot = await getUiSnapshot(plugin);
      let refreshTimer = null;
      let maintenanceTimer = null;
      const refreshSnapshot = () => {
        if (refreshTimer !== null) return;
        refreshTimer = setTimeout(async () => {
          refreshTimer = null;
          try {
            const latest = await plugin.getUiSnapshot();
            wasm.apply_hosted_snapshot(latest.snapshot);
          } catch (error) {
            console.error("Unable to refresh Felrax canvas state", error);
          }
        }, 20);
      };
      globalThis.__felraxCanvasCommand = command => {
        void plugin.request(command.type, command)
          .then(result => {
            wasm.complete_hosted_command(command, result);
            refreshSnapshot();
          })
          .catch(error => {
            console.error("Felrax canvas command failed", error);
          });
      };
      await wasm.start_hosted_map();
      await plugin.subscribe({
        groups: true,
        mapObjects: true,
        presence: true,
        discovery: true,
      });
      let snapshotApplied = false;
      const pendingEvents = [];
      plugin.addEventListener("event", event => {
        if (!snapshotApplied) {
          pendingEvents.push(event.detail);
          return;
        }
        wasm.apply_hosted_event(event.detail);
        if (event.detail.type.startsWith("group") || event.detail.type.startsWith("nearby")) {
          refreshSnapshot();
        }
      });
      wasm.apply_hosted_snapshot(initialSnapshot.snapshot);
      snapshotApplied = true;
      pendingEvents.sort((left, right) => left.cursor - right.cursor);
      for (const event of pendingEvents) wasm.apply_hosted_event(event);
      maintenanceTimer = setInterval(() => {
        void plugin.heartbeat().catch(error => {
          console.error("Felrax hosted heartbeat failed", error);
        });
      }, 1_000);
      refreshSnapshot();
      const handle = runtimeHandle("hosted", host.kind ?? "native", true, plugin);
      const close = handle.close;
      handle.close = () => {
        if (refreshTimer !== null) clearTimeout(refreshTimer);
        if (maintenanceTimer !== null) clearInterval(maintenanceTimer);
        close();
      };
      return handle;
    }
    return runtimeHandle("hosted", host.kind ?? "native", true, plugin);
  }

  return startFelraxStandaloneRuntime(options);
}

export async function startFelraxStandaloneRuntime(options = {}) {
  if (!options.wasm) {
    throw new Error("Standalone browser mode requires the initialized Felrax WASM module");
  }

  const { wasm } = options;
  if (options.startMap !== false) await wasm.start_map();

  const connections = new Map();
  let closed = false;

  function disconnect(id, entry) {
    connections.delete(id);
    entry.transport.stop();
    entry.network?.stop();
  }

  async function connect(server) {
    const transport = createFelraxWebSocketTransport(server.endpoint, {
      RelaySocket: wasm.RelaySocket,
      ...options.transport,
      credentials: () => JSON.parse(wasm.getServerGroupFilter()),
    });
    const entry = { scope: server.scope, transport };
    connections.set(server.id, entry);
    try {
      const network = await wasm.startNetwork(transport, server.id);
      if (connections.get(server.id) !== entry) {
        network.stop();
        return;
      }
      entry.network = network;
      transport.startLive(network);
    } catch (error) {
      if (connections.get(server.id) === entry) {
        disconnect(server.id, entry);
        console.error("Unable to start Felrax relay", error);
      }
    }
  }

  async function syncConnections() {
    if (closed) return;
    const desired = new Map(wasm.getBrowserServers().map(server => [server.id, server]));
    for (const [id, entry] of connections) {
      if (desired.get(id)?.scope !== entry.scope) disconnect(id, entry);
    }
    await Promise.all([...desired.values()]
      .filter(server => !connections.has(server.id))
      .map(connect));
  }

  const notifications = wasm.subscribeBrowserNotifications();
  const notificationTimer = setInterval(() => {
    try {
      for (const notification of notifications.drain()) {
        globalThis.dispatchEvent(new CustomEvent("felrax-notification", {
          detail: notification,
        }));
      }
    } catch (error) {
      console.error("Unable to deliver Felrax browser notifications", error);
    }
  }, 500);

  const handle = runtimeHandle("standalone", "browser", false, null);
  handle.close = () => {
    if (closed) return;
    closed = true;
    wasm.setBrowserProfileChangeHandler(undefined);
    clearInterval(notificationTimer);
    notifications.free?.();
    for (const [id, entry] of connections) disconnect(id, entry);
  };

  wasm.setBrowserProfileChangeHandler(() => {
    void syncConnections().catch(error => console.error("Unable to read Felrax relay settings", error));
  });
  try {
    await syncConnections();
  } catch (error) {
    handle.close();
    throw error;
  }
  return handle;
}

async function getUiSnapshot(plugin) {
  let error;
  for (let attempt = 0; attempt < 20; attempt += 1) {
    try {
      return await plugin.getUiSnapshot();
    } catch (nextError) {
      error = nextError;
      await new Promise(resolve => setTimeout(resolve, 100));
    }
  }
  throw error ?? new Error("Felrax native UI snapshot is unavailable");
}

function runtimeHandle(mode, platform, persistent, plugin) {
  return {
    mode,
    platform,
    persistent,
    plugin,
    close() {
      plugin?.close();
    },
  };
}

import { detectFelraxHost } from "./felrax-host.js";
import { createFelraxRestTransport } from "./felrax-rest-transport.js";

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
  const host = options.host ?? detectFelraxHost();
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

  if (options.startMap !== false) await options.wasm.start_map();
  if (options.server) {
    if (options.startMap === false) {
      throw new Error("Browser server configuration requires the Felrax map runtime to be initialized");
    }
    options.wasm.configureBrowserServer(options.server.name, options.server.endpoint);
  }
  let network = null;
  let transport = null;
  let closed = false;
  let starting = false;
  let startFailed = false;
  let connectionTimer = null;
  let notificationTimer = null;

  function disconnect() {
    transport?.stop();
    network?.stop();
    transport = null;
    network = null;
  }

  async function syncConnection() {
    if (closed || !options.wasm.isPublicServerEnabled()) {
      disconnect();
      startFailed = false;
      return;
    }
    if (network || starting || startFailed) return;
    starting = true;
    const nextTransport = createFelraxRestTransport(options.serverUrl, {
      ...options.transport,
      groupFilter: () => JSON.parse(options.wasm.getServerGroupFilter()),
    });
    try {
      const nextNetwork = await options.wasm.startNetwork(nextTransport);
      if (closed || !options.wasm.isPublicServerEnabled()) {
        nextTransport.stop();
        nextNetwork.stop();
        return;
      }
      transport = nextTransport;
      network = nextNetwork;
      void transport.startLive(network);
    } catch (error) {
      nextTransport.stop();
      startFailed = true;
      throw error;
    } finally {
      starting = false;
    }
  }

  notificationTimer = setInterval(() => {
    if (!network) return;
    try {
      for (const notification of network.drainNotifications()) {
        globalThis.dispatchEvent(new CustomEvent("felrax-notification", {
          detail: notification,
        }));
      }
    } catch (error) {
      console.error("Unable to deliver Felrax browser notifications", error);
    }
  }, 500);

  if (options.serverUrl) {
    await syncConnection();
    connectionTimer = setInterval(() => {
      void syncConnection().catch(error => {
        console.error("Unable to start Felrax server connection", error);
      });
    }, 250);
  }
  const handle = runtimeHandle("standalone", "browser", false, null);
  handle.close = () => {
    closed = true;
    if (connectionTimer !== null) clearInterval(connectionTimer);
    if (notificationTimer !== null) clearInterval(notificationTimer);
    disconnect();
  };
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

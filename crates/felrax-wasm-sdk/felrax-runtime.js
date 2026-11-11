import { FelraxPlugin } from "./felrax-plugin.js";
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

  if (!options.wasm) {
    throw new Error("Standalone browser mode requires the initialized Felrax WASM module");
  }

  if (options.startMap !== false) await options.wasm.start_map();
  let network = null;
  let transport = null;
  if (options.serverUrl) {
    transport = createFelraxRestTransport(options.serverUrl, {
      ...options.transport,
      groupFilter: () => JSON.parse(options.wasm.getServerGroupFilter()),
    });
    network = await options.wasm.startNetwork(transport);
    void transport.startLive(network);
  }
  const plugin = await FelraxPlugin.connect(manifest, null, options.wasm.FelraxPluginClient);
  const handle = runtimeHandle("standalone", "browser", false, plugin);
  handle.close = () => {
    plugin.close();
    network?.stop();
    transport?.stop();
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
      plugin.close();
    },
  };
}

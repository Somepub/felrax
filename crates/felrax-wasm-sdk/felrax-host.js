export function installAndroidFelraxHost(nativeBridge = globalThis.FelraxNative) {
  if (!nativeBridge) return null;

  globalThis.__felraxPowerSnapshot = () => {
    try {
      const raw = nativeBridge.powerSnapshot?.();
      return raw ? JSON.parse(raw) : {};
    } catch (_) {
      return {};
    }
  };

  let nextRequestId = 0;
  const pending = new Map();
  const subscribers = new Map();
  const statusSubscribers = new Set();

  globalThis.__felraxHostResponse = (id, responseJson) => {
    const request = pending.get(id);
    if (!request) return;
    pending.delete(id);
    try {
      request.resolve(JSON.parse(responseJson));
    } catch (error) {
      request.reject(error);
    }
  };

  globalThis.__felraxHostEvent = (sessionId, eventJson) => {
    const event = JSON.parse(eventJson);
    for (const listener of subscribers.get(String(sessionId)) ?? []) listener(event);
  };

  globalThis.__felraxHostStatus = status => {
    for (const listener of statusSubscribers) listener(status);
  };

  const host = {
    kind: "android",
    persistent: true,
    request(payload) {
      const id = String(++nextRequestId);
      return new Promise((resolve, reject) => {
        pending.set(id, { resolve, reject });
        nativeBridge.request(id, JSON.stringify(payload));
      });
    },
    subscribe(sessionId, listener) {
      const key = String(sessionId);
      const listeners = subscribers.get(key) ?? new Set();
      listeners.add(listener);
      subscribers.set(key, listeners);
      nativeBridge.subscribe(key);
      return () => {
        listeners.delete(listener);
        if (listeners.size === 0) {
          subscribers.delete(key);
          nativeBridge.unsubscribe(key);
        }
      };
    },
    subscribeStatus(listener) {
      statusSubscribers.add(listener);
      return () => statusSubscribers.delete(listener);
    },
  };

  globalThis.felraxHost = host;
  return host;
}

export function detectFelraxHost() {
  if (globalThis.felraxHost) return globalThis.felraxHost;
  const invoke = globalThis.__TAURI__?.core?.invoke;
  if (typeof invoke === "function") {
    const host = createTauriHost(invoke);
    globalThis.felraxHost = host;
    return host;
  }
  if (globalThis.pywebview?.api) {
    const host = createPythonHost(globalThis.pywebview.api);
    globalThis.felraxHost = host;
    return host;
  }
  if (globalThis.FelraxNative) return installAndroidFelraxHost(globalThis.FelraxNative);
  return null;
}

function createPythonHost(api) {
  return {
    kind: "python-webview",
    persistent: true,
    async request(payload) {
      const response = await api.plugin_request(JSON.stringify(payload));
      return typeof response === "string" ? JSON.parse(response) : response;
    },
    subscribe(sessionId, listener) {
      let active = true;
      void (async () => {
        while (active) {
          try {
            const event = await api.wait_plugin_event(sessionId, 1_000);
            if (!active) break;
            if (event != null) listener(typeof event === "string" ? JSON.parse(event) : event);
          } catch (error) {
            if (active) console.error("Felrax Python event bridge failed", error);
            break;
          }
        }
      })();
      return () => { active = false; };
    },
  };
}

function createTauriHost(invoke) {
  globalThis.__felraxPowerCache = globalThis.__felraxPowerCache ?? {};
  globalThis.__felraxPowerSnapshot = () => globalThis.__felraxPowerCache;
  const refreshPower = () => invoke("power_snapshot")
    .then(value => { globalThis.__felraxPowerCache = value ?? {}; })
    .catch(() => {});
  refreshPower();
  globalThis.setInterval(refreshPower, 2_000);

  return {
    kind: "tauri",
    persistent: true,
    async request(payload) {
      const response = await invoke("plugin_request", {
        requestJson: JSON.stringify(payload),
      });
      return typeof response === "string" ? JSON.parse(response) : response;
    },
    subscribe(sessionId, listener) {
      let active = true;
      void (async () => {
        while (active) {
          try {
            const event = await invoke("wait_plugin_event", {
              sessionId,
              timeoutMs: 1_000,
            });
            if (!active) break;
            if (event != null) {
              listener(typeof event === "string" ? JSON.parse(event) : event);
            }
          } catch (error) {
            if (active) console.error("Felrax Tauri event bridge failed", error);
            break;
          }
        }
      })();
      return () => { active = false; };
    },
  };
}

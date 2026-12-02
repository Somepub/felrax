function decodeBase64(value) {
  const binary = atob(value);
  return Uint8Array.from(binary, character => character.charCodeAt(0));
}

function query(values) {
  const params = new URLSearchParams();
  for (const [name, value] of Object.entries(values)) {
    if (value !== undefined && value !== null) params.set(name, String(value));
  }
  return params;
}

export function createFelraxRestTransport(serverUrl, options = {}) {
  const baseUrl = serverUrl.replace(/\/$/, "");
  const fetchImpl = options.fetch ?? globalThis.fetch.bind(globalThis);
  const abort = new AbortController();
  let liveCursor = null;
  let liveGeneration = 0;
  let liveTask = null;

  function requestHeaders(extra = {}) {
    const filter = options.groupFilter?.() ?? {};
    const headers = { ...extra };
    if (Array.isArray(filter.groups)) headers["x-felrax-groups"] = filter.groups.join(",");
    if (typeof filter.deviceKey === "string") headers["x-felrax-device-key"] = filter.deviceKey;
    if (typeof filter.deviceAuth === "string") headers["x-felrax-device-auth"] = filter.deviceAuth;
    return headers;
  }

  async function fetchPage(request) {
    const response = await fetchImpl(`${baseUrl}/v1/envelopes?${query({
      afterCursor: request.afterCursor,
      beforeCursor: request.beforeCursor,
      limit: request.limit,
      newestFirst: request.newestFirst,
      currentStateOnly: request.currentStateOnly,
      excludeRetainedStateHistory: request.excludeRetainedStateHistory ?? !request.retainedStateOnly,
      retainedStateOnly: request.retainedStateOnly ?? false,
      excludeState: request.excludeState ?? false,
      senderScopedState: request.senderScopedState ?? false,
      skipMessageCount: request.skipMessageCount ?? false,
      maxBytes: options.maxBytes,
    })}`, { headers: requestHeaders(), signal: abort.signal });
    if (!response.ok) throw new Error(`Felrax history failed: HTTP ${response.status}`);
    const page = await response.json();
    if (liveCursor === null) liveCursor = page.highWatermark;
    return {
      ...page,
      items: page.items.map(item => ({ ...item, bytes: decodeBase64(item.bytes) })),
    };
  }

  async function send(bytes) {
    const response = await fetchImpl(`${baseUrl}/v1/envelopes`, {
      method: "POST",
      headers: requestHeaders({ "content-type": "application/x-protobuf" }),
      body: bytes,
      signal: abort.signal,
    });
    if (!response.ok) throw new Error(`Felrax send failed: HTTP ${response.status}`);
  }

  async function startLive(networkHandle) {
    if (liveTask) return liveTask;
    liveTask = (async () => {
      let connected = false;
      const initialRetryDelay = options.retryMs ?? 1000;
      let retryDelay = initialRetryDelay;
      const markConnected = () => {
        if (connected) return;
        liveGeneration += 1;
        connected = true;
        networkHandle.setConnected(liveGeneration);
        console.info(`Felrax REST transport connected to ${baseUrl} at cursor ${liveCursor}`);
      };

      while (!abort.signal.aborted) {
        try {
          if (liveCursor === null) {
            const bootstrap = await fetchImpl(`${baseUrl}/v1/envelopes?${query({
              limit: 1,
              newestFirst: true,
              maxBytes: options.maxBytes,
            })}`, { headers: requestHeaders(), signal: abort.signal });
            if (!bootstrap.ok) {
              throw new Error(`Felrax live bootstrap failed: HTTP ${bootstrap.status}`);
            }
            const page = await bootstrap.json();
            liveCursor = page.highWatermark;
            markConnected();
          }

          const response = await fetchImpl(`${baseUrl}/v1/live?${query({
            afterCursor: liveCursor,
            limit: options.liveLimit ?? 1000,
            maxBytes: options.maxBytes,
            waitMs: options.waitMs ?? 25000,
          })}`, { headers: requestHeaders(), signal: abort.signal });
          if (!response.ok) throw new Error(`Felrax live receive failed: HTTP ${response.status}`);
          const page = await response.json();
          markConnected();
          retryDelay = initialRetryDelay;
          for (const item of page.items) {
            networkHandle.deliverEnvelope(decodeBase64(item.bytes));
            liveCursor = Math.max(liveCursor, item.cursor);
          }
          if (!page.hasMore) liveCursor = Math.max(liveCursor, page.highWatermark);
        } catch (error) {
          if (abort.signal.aborted) break;
          if (connected) networkHandle.setDisconnected(liveGeneration);
          else networkHandle.setRetrying();
          connected = false;
          console.error(
            `Felrax REST transport failed for ${baseUrl}; retrying in ${retryDelay}ms`,
            error,
          );
          await new Promise(resolve => {
            let timer;
            const finish = () => {
              abort.signal.removeEventListener("abort", stopWaiting);
              resolve();
            };
            const stopWaiting = () => {
              clearTimeout(timer);
              finish();
            };
            timer = setTimeout(finish, retryDelay);
            if (abort.signal.aborted) stopWaiting();
            else abort.signal.addEventListener("abort", stopWaiting, { once: true });
          });
          retryDelay = Math.min(retryDelay * 2, options.maxRetryMs ?? 30000);
        }
      }
    })();
    return liveTask;
  }

  function stop() {
    abort.abort();
  }

  return { fetch: fetchPage, send, startLive, stop };
}

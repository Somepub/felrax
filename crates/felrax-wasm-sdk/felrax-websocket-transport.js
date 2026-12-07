export function createFelraxWebSocketTransport(endpoint, options = {}) {
  const Socket = options.WebSocket ?? globalThis.WebSocket;
  const initialRetryDelay = options.retryMs ?? 1000;
  const credentials = options.credentials;
  let retryDelay = initialRetryDelay;
  let network;
  let socket;
  let stopped = false;
  let ready = false;
  let generation = 0;
  let retryTimer;
  let handshakeTimer;
  let handshakeCredentials;
  let activeGroupScope;
  let subscriptionSync = Promise.resolve();
  const readyWaiters = [];

  const relay = new options.RelaySocket(
    bytes => {
      if (!socket || !ready) throw new Error("Felrax WebSocket is unavailable");
      socket.send(bytes);
    },
    () => socket?.close(),
    options.requestTimeoutMs ?? 30000,
  );
  const offeredProtocol = relay.protocol();

  function groupScope(groups) {
    return JSON.stringify(groups ?? []);
  }

  function waitUntilReady() {
    if (ready) return Promise.resolve();
    if (stopped) return Promise.reject(new Error("Felrax WebSocket stopped"));
    return new Promise((resolve, reject) => readyWaiters.push({ resolve, reject }));
  }

  function notifyReady() {
    for (const waiter of readyWaiters.splice(0)) waiter.resolve();
  }

  function rejectReadyWaiters(error) {
    for (const waiter of readyWaiters.splice(0)) waiter.reject(error);
  }

  function ensureCurrentSubscription() {
    const pending = subscriptionSync.catch(() => {}).then(async () => {
      while (!stopped) {
        if (!ready) await waitUntilReady();
        if (stopped) throw new Error("Felrax WebSocket stopped");

        const currentCredentials = credentials();
        const desiredGroupScope = groupScope(currentCredentials.groups);
        if (desiredGroupScope === activeGroupScope) return;

        try {
          await relay.updateSubscription(currentCredentials.groups);
          activeGroupScope = desiredGroupScope;
        } catch (error) {
          if (!ready && !stopped) continue;
          throw error;
        }
      }
      throw new Error("Felrax WebSocket stopped");
    });
    subscriptionSync = pending;
    return pending;
  }

  function reconnect() {
    retryTimer = setTimeout(() => {
      retryTimer = undefined;
      connect();
    }, retryDelay);
    retryDelay = Math.min(retryDelay * 2, options.maxRetryMs ?? 30000);
  }

  function connect() {
    if (stopped) return;
    let ws;
    try {
      ws = new Socket(endpoint, offeredProtocol);
    } catch (error) {
      console.warn("Unable to open Felrax WebSocket", error);
      network.setRetrying();
      reconnect();
      return;
    }
    socket = ws;
    ws.binaryType = "arraybuffer";
    handshakeTimer = setTimeout(() => ws.close(), 10000);
    ws.onopen = () => {
      if (socket !== ws) return;
      try {
        handshakeCredentials = credentials();
        ws.send(JSON.stringify(handshakeCredentials));
      } catch (error) {
        console.warn("Unable to authenticate Felrax WebSocket", error);
        ws.close();
      }
    };
    ws.onmessage = event => {
      if (socket !== ws) return;
      if (!ready && event.data === "ready") {
        clearTimeout(handshakeTimer);
        activeGroupScope = groupScope(handshakeCredentials?.groups);
        handshakeCredentials = undefined;
        ready = true;
        retryDelay = initialRetryDelay;
        relay.ready();
        network.setConnected(++generation);
        notifyReady();
        return;
      }
      if (!ready || !(event.data instanceof ArrayBuffer)) {
        ws.close();
        return;
      }
      try {
        const envelope = relay.receive(new Uint8Array(event.data));
        if (envelope) network.deliverEnvelope(envelope);
      } catch (error) {
        console.warn("Unable to process Felrax WebSocket frame", error);
        ws.close();
      }
    };
    ws.onclose = () => {
      if (socket !== ws) return;
      socket = undefined;
      clearTimeout(handshakeTimer);
      const wasReady = ready;
      ready = false;
      activeGroupScope = undefined;
      handshakeCredentials = undefined;
      relay.disconnected();
      if (wasReady) network.setDisconnected(generation);
      else network.setRetrying();
      reconnect();
    };
  }

  return {
    send(bytes) {
      if (stopped) return Promise.reject(new Error("Felrax WebSocket stopped"));
      const currentCredentials = credentials();
      if (ready && groupScope(currentCredentials.groups) === activeGroupScope) {
        return relay.send(bytes);
      }
      return ensureCurrentSubscription().then(() => relay.send(bytes));
    },
    fetchProtobuf(bytes) {
      if (stopped) return Promise.reject(new Error("Felrax WebSocket stopped"));
      const currentCredentials = credentials();
      if (ready && groupScope(currentCredentials.groups) === activeGroupScope) {
        return relay.fetchProtobuf(bytes);
      }
      return ensureCurrentSubscription().then(() => relay.fetchProtobuf(bytes));
    },
    updateSubscription() {
      return ensureCurrentSubscription();
    },
    startLive(handle) {
      if (network || stopped) return;
      network = handle;
      connect();
    },
    stop() {
      if (stopped) return;
      stopped = true;
      rejectReadyWaiters(new Error("Felrax WebSocket stopped"));
      clearTimeout(retryTimer);
      clearTimeout(handshakeTimer);
      const active = socket;
      socket = undefined;
      ready = false;
      active?.close();
      relay.stop();
      relay.free?.();
    },
  };
}

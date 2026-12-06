export function createFelraxWebSocketTransport(endpoint, options = {}) {
  const Socket = options.WebSocket ?? globalThis.WebSocket;
  const initialRetryDelay = options.retryMs ?? 1000;
  let retryDelay = initialRetryDelay;
  let network;
  let socket;
  let stopped = false;
  let ready = false;
  let generation = 0;
  let retryTimer;
  let handshakeTimer;

  const relay = new options.RelaySocket(
    bytes => {
      if (!socket || !ready) throw new Error("Felrax WebSocket is unavailable");
      socket.send(bytes);
    },
    () => socket?.close(),
    options.requestTimeoutMs ?? 30000,
  );

  function reconnect() {
    retryTimer = setTimeout(connect, retryDelay);
    retryDelay = Math.min(retryDelay * 2, options.maxRetryMs ?? 30000);
  }

  function connect() {
    if (stopped) return;
    let ws;
    try {
      ws = new Socket(endpoint, relay.protocol());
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
        ws.send(JSON.stringify(options.credentials()));
      } catch (error) {
        console.warn("Unable to authenticate Felrax WebSocket", error);
        ws.close();
      }
    };
    ws.onmessage = event => {
      if (socket !== ws) return;
      if (!ready && event.data === "ready") {
        clearTimeout(handshakeTimer);
        ready = true;
        retryDelay = initialRetryDelay;
        relay.ready();
        network.setConnected(++generation);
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
      relay.disconnected();
      if (ready) network.setDisconnected(generation);
      else network.setRetrying();
      ready = false;
      reconnect();
    };
  }

  return {
    send: bytes => stopped ? Promise.reject(new Error("Felrax WebSocket stopped")) : relay.send(bytes),
    fetchProtobuf: bytes => stopped ? Promise.reject(new Error("Felrax WebSocket stopped")) : relay.fetchProtobuf(bytes),
    startLive(handle) {
      if (network || stopped) return;
      network = handle;
      connect();
    },
    stop() {
      if (stopped) return;
      stopped = true;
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

import assert from "node:assert/strict";
import test from "node:test";
import { createFelraxWebSocketTransport } from "../felrax-websocket-transport.js";

function setup(t) {
  const sockets = [];
  const events = [];
  class Socket {
    constructor(url, protocol) {
      Object.assign(this, { url, protocol, sent: [] });
      sockets.push(this);
    }
    send(message) { this.sent.push(message); }
    close() { this.onclose?.(); }
    ready() {
      this.onopen();
      this.onmessage({ data: "ready" });
    }
  }
  class RelaySocket {
    constructor(write) { this.write = write; }
    protocol() { return "test-relay"; }
    ready() { events.push("relay-ready"); }
    disconnected() { events.push("relay-disconnected"); }
    stop() { events.push("relay-stopped"); }
    receive(bytes) {
      events.push(["frame", [...bytes]]);
      return Uint8Array.of(9);
    }
    send(bytes) { this.write(bytes); }
  }
  const transport = createFelraxWebSocketTransport("wss://relay.test/v1/ws", {
    WebSocket: Socket,
    RelaySocket,
    credentials: () => ({ groups: [], deviceKey: "key", deviceAuth: "auth" }),
    retryMs: 1,
  });
  t.after(() => transport.stop());
  transport.startLive({
    setConnected: generation => events.push(["ready", generation]),
    setDisconnected: generation => events.push(["closed", generation]),
    setRetrying: () => events.push("retrying"),
    deliverEnvelope: bytes => events.push(["live", [...bytes]]),
  });
  return { transport, sockets, events };
}

test("forwards opaque binary frames to and from the relay codec", t => {
  const { transport, sockets: [socket], events } = setup(t);
  assert.equal(socket.protocol, "test-relay");
  assert.equal(socket.binaryType, "arraybuffer");
  assert.deepEqual(socket.sent, []);
  socket.ready();
  assert.deepEqual(JSON.parse(socket.sent[0]), { groups: [], deviceKey: "key", deviceAuth: "auth" });
  transport.send(Uint8Array.of(1, 2));
  assert.deepEqual(socket.sent[1], Uint8Array.of(1, 2));
  socket.onmessage({ data: Uint8Array.of(3, 4).buffer });
  assert.deepEqual(events, ["relay-ready", ["ready", 1], ["frame", [3, 4]], ["live", [9]]]);
});

test("notifies the relay codec on reconnect and stop", t => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const { transport, sockets, events } = setup(t);
  sockets[0].ready();
  sockets[0].close();
  t.mock.timers.tick(1);
  sockets[1].ready();
  transport.stop();
  assert.deepEqual(events, [
    "relay-ready", ["ready", 1],
    "relay-disconnected", ["closed", 1],
    "relay-ready", ["ready", 2], "relay-stopped",
  ]);
});

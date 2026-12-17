import assert from "node:assert/strict";
import test from "node:test";
import { startFelraxRuntime, startFelraxStandaloneRuntime } from "../felrax-runtime.js";

class RelaySocket {
  protocol() { return "test-relay"; }
  stop() {}
}

test("browser starts and replaces the live connection on subscription changes", async t => {
  let profileChanged;
  let enabled = false;
  let subscription = "device-without-groups";
  let starts = 0;
  let stops = 0;
  const sockets = [];
  class Socket {
    constructor(url) {
      this.url = url;
      sockets.push(this);
    }
    close() { this.closed = true; }
  }
  const runtime = await startFelraxStandaloneRuntime({
    startMap: false,
    wasm: {
      RelaySocket,
      setBrowserProfileChangeHandler: callback => { profileChanged = callback; },
      getBrowserServers: () => enabled ? [{ id: 'public', endpoint: 'wss://example.test/v1/ws', scope: subscription }] : [],
      subscribeBrowserNotifications: () => ({ drain: () => [] }),
      getServerGroupFilter: () => '{"groups":[]}',
      async startNetwork() {
        starts++;
        return { stop() { stops++; } };
      },
    },
    transport: { WebSocket: Socket },
  });
  t.after(() => runtime.close());
  const settle = () => new Promise(resolve => setImmediate(resolve));
  assert.equal(starts, 0);
  enabled = true;
  profileChanged();
  await settle();
  assert.equal(starts, 1);
  assert.equal(sockets[0].url, "wss://example.test/v1/ws");
  profileChanged();
  await settle();
  assert.equal(starts, 1);
  subscription = "device-with-group";
  profileChanged();
  await settle();
  assert.equal(starts, 2);
  assert.equal(stops, 1);
  assert.equal(sockets[0].closed, true);
  enabled = false;
  profileChanged();
  await settle();
  assert.equal(stops, 2);
  assert.equal(sockets[1].closed, true);
  runtime.close();
  assert.equal(profileChanged, undefined);
});

test("disabling during asynchronous startup prevents WebSocket creation", async t => {
  let profileChanged;
  let enabled = false;
  let resolveStart;
  let stopped = false;
  const runtime = await startFelraxStandaloneRuntime({
    startMap: false,
    wasm: {
      RelaySocket,
      setBrowserProfileChangeHandler: callback => { profileChanged = callback; },
      getBrowserServers: () => enabled ? [{ id: 'public', endpoint: 'wss://example.test/v1/ws', scope: 'device' }] : [],
      subscribeBrowserNotifications: () => ({ drain: () => [] }),
      getServerGroupFilter: () => '{}',
      startNetwork: () => new Promise(resolve => { resolveStart = resolve; }),
    },
    transport: { WebSocket: class { constructor() { assert.fail("unexpected socket"); } } },
  });
  t.after(() => runtime.close());
  enabled = true;
  profileChanged();
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(typeof resolveStart, "function");
  enabled = false;
  profileChanged();
  resolveStart({ stop() { stopped = true; } });
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(stopped, true);
});

test("changing one saved relay keeps the other relay connected", async t => {
  const first = { id: "first", endpoint: "wss://first.test/v1/ws", scope: "first" };
  const second = { id: "second", endpoint: "wss://second.test/v1/ws", scope: "second" };
  let servers = [first, second];
  let profileChanged;
  const started = [];
  const stopped = [];
  const runtime = await startFelraxStandaloneRuntime({
    startMap: false,
    transport: { WebSocket: class { close() {} } },
    wasm: {
      RelaySocket,
      getBrowserServers: () => servers,
      getServerGroupFilter: () => '{}',
      subscribeBrowserNotifications: () => ({ drain: () => [] }),
      setBrowserProfileChangeHandler: callback => { profileChanged = callback; },
      async startNetwork(_transport, id) {
        started.push(id);
        return { stop: () => stopped.push(id) };
      },
    },
  });
  t.after(() => runtime.close());
  servers = [second, { ...first, endpoint: "wss://new.test/v1/ws", scope: "changed" }];
  profileChanged();
  await new Promise(resolve => setImmediate(resolve));
  assert.deepEqual(started, ["first", "second", "first"]);
  assert.deepEqual(stopped, ["first"]);
});

test("hosted map completes successful canvas commands in WASM", async () => {
  const completed = [];
  const host = {
    kind: "test",
    async request(request) {
      if (request.type === "connect") {
        return { ok: true, sessionId: 7 };
      }
      if (request.type === "getUiSnapshot") {
        return { ok: true, result: { snapshot: {} } };
      }
      if (request.type === "createMapObject") {
        return {
          ok: true,
          result: {
            type: "mapObject",
            object: { id: request.object.id },
          },
        };
      }
      return { ok: true, result: { type: "accepted" } };
    },
    subscribe() {
      return () => {};
    },
  };
  const wasm = {
    async start_hosted_map() {},
    apply_hosted_snapshot() {},
    apply_hosted_event() {},
    complete_hosted_command(command, result) {
      completed.push({ command, result });
    },
  };
  const runtime = await startFelraxRuntime({ host, wasm });
  const command = {
    type: "createMapObject",
    object: { id: "marker-1" },
    persistence: "persistent",
  };

  globalThis.__felraxCanvasCommand(command);
  await new Promise(resolve => setTimeout(resolve, 0));

  assert.deepEqual(completed, [{
    command,
    result: { type: "mapObject", object: { id: "marker-1" } },
  }]);
  runtime.close();
  delete globalThis.__felraxCanvasCommand;
});

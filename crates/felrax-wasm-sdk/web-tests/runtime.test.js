import assert from "node:assert/strict";
import test from "node:test";
import { startFelraxRuntime, startFelraxStandaloneRuntime } from "../felrax-runtime.js";

test("browser server toggle starts one connection and aborts it when disabled", async t => {
  let poll;
  let enabled = false;
  let starts = 0;
  let stops = 0;
  let timerCleared = false;
  const requests = [];
  t.mock.method(globalThis, "setInterval", callback => { poll = callback; return 1; });
  t.mock.method(globalThis, "clearInterval", () => { timerCleared = true; });
  const runtime = await startFelraxStandaloneRuntime({
    startMap: false,
    serverUrl: "/api",
    wasm: {
      isPublicServerEnabled: () => enabled,
      getServerGroupFilter: () => '{"groups":[]}',
      async startNetwork() {
        starts++;
        return { setConnected() {}, setDisconnected() {}, setRetrying() {}, stop() { stops++; } };
      },
    },
    transport: {
      fetch: async (url, { signal }) => {
        requests.push({ url, signal });
        if (url.includes("/v1/envelopes")) {
          return { ok: true, json: async () => ({ highWatermark: 1, items: [] }) };
        }
        return new Promise((resolve, reject) => {
          signal.addEventListener("abort", () => reject(new Error("aborted")), { once: true });
        });
      },
    },
  });
  t.after(() => runtime.close());
  const settle = () => new Promise(resolve => setImmediate(resolve));
  assert.equal(starts, 0);
  assert.equal(requests.length, 0);
  enabled = true;
  poll();
  await settle();
  assert.equal(starts, 1);
  assert.equal(requests.length, 2);
  for (let i = 0; i < 5; i++) poll();
  await settle();
  assert.equal(starts, 1);
  assert.equal(requests.length, 2);
  enabled = false;
  poll();
  await settle();
  assert.equal(stops, 1);
  assert.ok(requests.every(request => request.signal.aborted));
  enabled = true;
  poll();
  await settle();
  assert.equal(starts, 2);
  runtime.close();
  await settle();
  assert.equal(stops, 2);
  assert.equal(timerCleared, true);
  poll();
  await settle();
  assert.equal(starts, 2);
});

test("disabling during asynchronous browser connection startup prevents REST requests", async t => {
  let poll;
  let enabled = false;
  let resolveStart;
  let stopped = false;
  let requests = 0;
  t.mock.method(globalThis, "setInterval", callback => { poll = callback; return 1; });
  t.mock.method(globalThis, "clearInterval", () => {});
  const runtime = await startFelraxStandaloneRuntime({
    startMap: false,
    serverUrl: "/api",
    wasm: {
      isPublicServerEnabled: () => enabled,
      getServerGroupFilter: () => '{}',
      startNetwork: () => new Promise(resolve => { resolveStart = resolve; }),
    },
    transport: { fetch: async () => { requests++; throw new Error("unexpected request"); } },
  });
  t.after(() => runtime.close());
  enabled = true;
  poll();
  enabled = false;
  poll();
  resolveStart({ stop() { stopped = true; } });
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(stopped, true);
  assert.equal(requests, 0);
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

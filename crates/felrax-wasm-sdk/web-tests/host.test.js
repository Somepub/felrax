import assert from "node:assert/strict";
import test from "node:test";
import { detectFelraxHost, installAndroidFelraxHost } from "../felrax-host.js";
import { FelraxPlugin } from "../felrax-plugin.js";

test("Android host correlates responses and routes events by session", async () => {
  let request;
  const native = {
    request(id, json) {
      request = { id, value: JSON.parse(json) };
    },
    subscribe() {},
    unsubscribe() {},
  };
  const host = installAndroidFelraxHost(native);
  const pending = host.request({ type: "heartbeat" });
  assert.equal(request.value.type, "heartbeat");
  globalThis.__felraxHostResponse(request.id, JSON.stringify({ ok: true }));
  assert.deepEqual(await pending, { ok: true });

  let event;
  const unsubscribe = host.subscribe(9, value => { event = value; });
  globalThis.__felraxHostEvent("9", JSON.stringify({ type: "groupAdded" }));
  assert.deepEqual(event, { type: "groupAdded" });
  unsubscribe();
  delete globalThis.felraxHost;
});

test("hosted plugin requests await asynchronous native responses", async () => {
  const requests = [];
  const host = {
    async request(request) {
      requests.push(request);
      if (request.type === "connect") {
        return { ok: true, sessionId: 7, result: { type: "welcome" } };
      }
      return { ok: true, sessionId: 7, result: { type: "heartbeat", serverTime: 1 } };
    },
    subscribe() { return () => {}; },
  };
  const plugin = await FelraxPlugin.connect({ id: "felrax.internal.webview", capabilities: [] }, host);
  const heartbeat = await plugin.heartbeat();
  assert.equal(heartbeat.serverTime, 1);
  assert.equal(requests[1].type, "heartbeat");
  plugin.close();
});

test("Tauri host uses the same JSON request contract", async t => {
  const requests = [];
  t.mock.method(globalThis, "setInterval", () => 1);
  t.after(() => {
    delete globalThis.felraxHost;
    delete globalThis.__TAURI__;
  });
  globalThis.__TAURI__ = {
    core: {
      async invoke(command, values) {
        requests.push({ command, values });
        return JSON.stringify({ ok: true, requestId: "tauri" });
      },
    },
  };
  const host = detectFelraxHost();
  const response = await host.request({ requestId: "tauri", type: "heartbeat" });
  assert.equal(host.kind, "tauri");
  const request = requests.find(entry => entry.command === "plugin_request");
  assert.ok(request);
  assert.equal(JSON.parse(request.values.requestJson).type, "heartbeat");
  assert.equal(response.ok, true);
});

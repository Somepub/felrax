import assert from "node:assert/strict";
import test from "node:test";
import { createFelraxRestTransport } from "../felrax-rest-transport.js";

test("REST transport decodes history and preserves its first high watermark", async () => {
  const calls = [];
  const responses = [
    { storeId: "test", highWatermark: 4, items: [{ cursor: 1, bytes: "AQI=" }], hasMore: false },
    { storeId: "test", highWatermark: 8, items: [{ cursor: 5, bytes: "AwQ=" }], hasMore: false },
  ];
  const transport = createFelraxRestTransport("https://example.test/", {
    fetch: async url => {
      calls.push(String(url));
      return { ok: true, json: async () => responses.shift() };
    },
    waitMs: 1,
  });
  const page = await transport.fetch({ afterCursor: 0, beforeCursor: 0, limit: 10, newestFirst: false });
  assert.deepEqual([...page.items[0].bytes], [1, 2]);

  const delivered = [];
  const live = transport.startLive({
    setConnected() {},
    setDisconnected() {},
    deliverEnvelope(bytes) {
      delivered.push([...bytes]);
      transport.stop();
    },
  });
  await live;
  assert.match(calls[1], /afterCursor=4/);
  assert.deepEqual(delivered, [[3, 4]]);
});

test("REST transport requests current map state explicitly", async () => {
  let requestedUrl;
  const transport = createFelraxRestTransport("https://example.test", {
    fetch: async url => {
      requestedUrl = new URL(String(url));
      return { ok: true, json: async () => ({
        storeId: "test", highWatermark: 42, items: [], hasMore: false,
        currentStateOnly: true,
      }) };
    },
  });
  const page = await transport.fetch({
    afterCursor: 0, beforeCursor: 0, limit: 100,
    newestFirst: true, currentStateOnly: true,
  });
  assert.equal(requestedUrl.searchParams.get("currentStateOnly"), "true");
  assert.equal(requestedUrl.searchParams.get("newestFirst"), "true");
  assert.equal(page.currentStateOnly, true);
});

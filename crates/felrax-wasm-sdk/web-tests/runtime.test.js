import assert from "node:assert/strict";
import test from "node:test";
import { startFelraxRuntime } from "../felrax-runtime.js";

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

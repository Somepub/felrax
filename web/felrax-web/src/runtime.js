import { detectFelraxHost } from "../../../crates/felrax-wasm-sdk/felrax-host.js";
import { startFelraxRuntime } from "../../../crates/felrax-wasm-sdk/felrax-runtime.js";
import { loadFelraxWebConfig } from "./web-config.js";

export async function connectRuntime(options = {}) {
  const config = await loadFelraxWebConfig();
  const query = new URLSearchParams(globalThis.location?.search ?? "");
  const host = query.get("standalone") === "1" ? null : detectFelraxHost();
  const wasmModuleUrl = new URL(
    options.wasmUrl ?? config.wasmUrl ??
      new URL(/* @vite-ignore */ "../wasm/felrax_wasm_sdk.js", import.meta.url).href,
    import.meta.url,
  ).href;
  const wasm = await import(/* @vite-ignore */ wasmModuleUrl);
  const wasmBinaryUrl = new URL("felrax_wasm_sdk_bg.wasm", wasmModuleUrl).href;
  await wasm.default(wasmBinaryUrl);
  if (host) return startFelraxRuntime({ host, wasm });

  return startFelraxRuntime({
    wasm,
    serverUrl: config.server.proxyPath,
    server: config.server,
  });
}

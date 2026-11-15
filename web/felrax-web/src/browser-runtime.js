import { startFelraxStandaloneRuntime } from "../../../crates/felrax-wasm-sdk/felrax-runtime.js";
import { loadFelraxWebConfig } from "./web-config.js";

export async function connectBrowserRuntime(options = {}) {
  const config = await loadFelraxWebConfig();
  const wasmModuleUrl = new URL(
    options.wasmUrl ?? config.wasmUrl ??
      new URL(/* @vite-ignore */ "../wasm/felrax_wasm_sdk.js", import.meta.url).href,
    import.meta.url,
  ).href;
  const wasm = await import(/* @vite-ignore */ wasmModuleUrl);
  const wasmBinaryUrl = new URL("felrax_wasm_sdk_bg.wasm", wasmModuleUrl).href;
  await wasm.default(wasmBinaryUrl);

  return startFelraxStandaloneRuntime({
    wasm,
    serverUrl: config.server.proxyPath,
    server: config.server,
  });
}

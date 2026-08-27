(async () => {
  const module = await import("./wasm/felrax_wasm_sdk.js");
  await module.default({ module_or_path: "./wasm/felrax_wasm_sdk_bg.wasm" });
  module.init_vt_worker();
  self.onmessage = (event) => {
    const result = module.process_message(event.data);
    self.postMessage(result, [result.buffer]);
  };
})();

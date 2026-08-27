import "./style.css";
import { connectRuntime } from "./runtime.js";

connectRuntime().then(runtime => {
  globalThis.felraxRuntime = runtime;
  globalThis.dispatchEvent(new CustomEvent("felrax-runtime-ready", { detail: runtime }));
}).catch(error => {
  console.error("Unable to start Felrax", error);
  globalThis.FelraxWebViewNative?.reportStartupError?.(
    `Unable to start Felrax: ${error?.message ?? error}`,
  );
});

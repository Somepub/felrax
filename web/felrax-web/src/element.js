import { connectRuntime } from "./runtime.js";

const ELEMENT_NAME = "felrax-map";
const CANVAS_ID = "felrax-map";
const STYLE_ID = "felrax-map-style";
const STYLE = [
  "felrax-map{display:block;position:relative;width:100%;height:100%;",
  "background:#101212;overflow:hidden}",
  "felrax-map>canvas{display:block;width:100%;height:100%;",
  "touch-action:none;overscroll-behavior:none}",
  "felrax-map>.felrax-map-status{position:absolute;inset:0;display:flex;",
  "align-items:center;justify-content:center;padding:24px;text-align:center;",
  "color:#f2f4f4;background:#101212;white-space:pre-wrap;",
  "font:14px/1.5 system-ui,-apple-system,sans-serif}",
].join("");

function installStyle() {
  if (document.getElementById(STYLE_ID)) return;
  const style = document.createElement("style");
  style.id = STYLE_ID;
  style.textContent = STYLE;
  document.head.appendChild(style);
}

class FelraxMapElement extends HTMLElement {
  connectedCallback() {
    if (this._started) return;
    this._started = true;
    installStyle();

    const canvas = document.createElement("canvas");
    canvas.id = CANVAS_ID;
    this.appendChild(canvas);

    const status = document.createElement("div");
    status.className = "felrax-map-status";
    status.textContent = "Starting Felrax\u2026";
    this.appendChild(status);

    const wasmUrl =
      this.getAttribute("wasm_url") || this.getAttribute("wasm-url") || undefined;
    connectRuntime({ wasmUrl })
      .then(runtime => {
        if (!this._started) {
          runtime.close();
          return;
        }
        status.remove();
        this._runtime = runtime;
        globalThis.felraxRuntime = runtime;
        globalThis.dispatchEvent(
          new CustomEvent("felrax-runtime-ready", { detail: runtime }),
        );
        this.dispatchEvent(
          new CustomEvent("felrax-ready", { detail: runtime, bubbles: true }),
        );
      })
      .catch(error => {
        const detail = (error && error.message) || String(error);
        status.textContent = "Unable to start Felrax\n\n" + detail;
        console.error("Unable to start Felrax", error);
        this.dispatchEvent(
          new CustomEvent("felrax-error", { detail: error, bubbles: true }),
        );
      });
  }

  disconnectedCallback() {
    this._started = false;

    if (globalThis.felraxRuntime === this._runtime) {
      globalThis.felraxRuntime = null;
    }

    const runtime = this._runtime;
    this._runtime = null;
    runtime?.close();
  }
}

if (!customElements.get(ELEMENT_NAME)) {
  customElements.define(ELEMENT_NAME, FelraxMapElement);
}

export { FelraxMapElement };

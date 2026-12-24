import "./style.css";
import { installBrowserNotifications } from "./browser-notifications.js";

installBrowserNotifications();

const runtimePromise = __FELRAX_HOSTED__
  ? import("./runtime.js").then(({ connectRuntime }) => connectRuntime())
  : import("./browser-runtime.js").then(({ connectBrowserRuntime }) => connectBrowserRuntime());

runtimePromise.then(runtime => {
  globalThis.felraxRuntime = runtime;
  globalThis.dispatchEvent(new CustomEvent("felrax-runtime-ready", { detail: runtime }));
}).catch(error => {
  console.error("Unable to start Felrax", error);
  const message = `Unable to start Felrax: ${error?.message ?? error}`;
  const notice = document.createElement("div");
  notice.className = "startup-error";
  notice.setAttribute("role", "alert");
  notice.textContent = message;
  document.body.append(notice);
  globalThis.FelraxWebViewNative?.reportStartupError?.(
    message,
  );
});

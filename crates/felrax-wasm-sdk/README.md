# @felrax/wasm-sdk-web

Embed a Felrax map in a browser or connect a web plugin to an existing Felrax
host. The package includes the compiled WebAssembly module, JavaScript
bindings and TypeScript declarations for the plugin and WASM APIs.

[Felrax](https://felrax.app) · [Browser example](https://github.com/Somepub/felrax/tree/develop/web/felrax-web) · [Report an issue](https://github.com/Somepub/felrax/issues)

One installation supports both integration paths.

- [Build a plugin](#build-a-plugin) when a host already runs Felrax.
- [Embed Felrax](#embed-felrax) when your page owns the runtime and map.

## Install

Use the `next` tag for release candidates.

```sh
npm install @felrax/wasm-sdk-web@next
```

## Build a plugin

The host must register the plugin ID and allow `groups.read` before this
example can list groups. Replace `example.group-list` with the registered ID.
Run the code after the host has installed its bridge.

```js
import { FelraxPlugin } from "@felrax/wasm-sdk-web/plugin";
import { detectFelraxHost } from "@felrax/wasm-sdk-web/host";

const host = detectFelraxHost();
if (!host) throw new Error("Open this plugin inside a Felrax host");

const plugin = await FelraxPlugin.connect({
  id: "example.group-list",
  capabilities: ["groups.read"],
}, host);

try {
  console.log(await plugin.listGroups());
} finally {
  plugin.close();
}
```

For a long-running plugin, keep the session open while listening for events
and call `plugin.close()` when the plugin unloads. The host owns the runtime.

[Plugin sessions and permissions](https://github.com/Somepub/felrax/blob/develop/docs/plugins.md)

## Embed Felrax

Start a standalone runtime to display a map on your own page. Use HTTPS
or localhost so the browser can access WebCrypto.

Add a canvas with the ID `felrax-map` to your page. Give it a visible size.

```html
<canvas id="felrax-map" style="width: 100%; height: 70vh"></canvas>
```

Run this JavaScript in the browser after the canvas exists. Use a bundler
that handles assets referenced by `new URL(..., import.meta.url)`.

```js
import init, * as wasm from "@felrax/wasm-sdk-web/wasm";
import { startFelraxStandaloneRuntime } from "@felrax/wasm-sdk-web/runtime";

await init();
const runtime = await startFelraxStandaloneRuntime({ wasm });
```

The initializer loads `felrax_wasm_sdk_bg.wasm` relative to the generated
bindings. Serve the binary with the `application/wasm` content type. If your
bundler moves the binary, pass its deployed URL explicitly in place of
`await init()`.

```js
await init({ module_or_path: "/assets/felrax_wasm_sdk_bg.wasm" });
```

Call `runtime.close()` when you finish using the runtime.

[Embedding guide](https://github.com/Somepub/felrax/blob/develop/docs/embed.md)

## Package entry points

| Import path | Purpose |
| --- | --- |
| `@felrax/wasm-sdk-web/plugin` or the package root | Felrax plugin client |
| `@felrax/wasm-sdk-web/wasm` | WASM initializer and generated bindings |
| `@felrax/wasm-sdk-web/wasm-binary` | Raw WASM asset for build tools |
| `@felrax/wasm-sdk-web/runtime` | Standalone and hosted runtime setup |
| `@felrax/wasm-sdk-web/host` | Native host detection and bridge setup |
| `@felrax/wasm-sdk-web/websocket-transport` | WebSocket relay transport |

## License

[GNU Affero General Public License v3.0 only](https://github.com/Somepub/felrax/blob/develop/LICENSE)

# Embed Felrax

Use the embed API to start Felrax inside your own application. Your app
controls when the runtime starts and stops. To extend an existing runtime
instead, see [Build a plugin](plugins.md).

Each platform has one [SDK ZIP](https://github.com/Somepub/felrax/releases)
for both integration paths. Use files from the same release throughout your app.

## Android

Extract the Android SDK ZIP. Add its `maven/` directory to the repositories
in `dependencyResolutionManagement` in your Gradle settings. For example, if
you extracted the ZIP into `felrax-sdk/` beside `settings.gradle.kts`, add
this line inside `repositories`.

```kotlin
maven { url = uri(settingsDir.resolve("felrax-sdk/maven")) }
```

In the app module, use the version from the archive name in your dependencies.

```kotlin
implementation("ee.felrax:felrax-android-sdk:<version>")
```

Keep the Maven directory intact so Gradle resolves the runtime, native UI
and supporting AARs. See [FelraxMapView](https://github.com/Somepub/felrax/blob/develop/android/native-host/src/main/java/app/felrax/FelraxMapView.kt)
for the native view and [Host lifetimes](host-lifecycle.md) for surface recreation.

## Linux and Windows

Include `felrax_sdk.h`. Link against `libfelrax_desktop_sdk.so` on Linux or
`felrax_desktop_sdk.dll.lib` with MSVC on Windows. Ship the corresponding
shared library with the application.

1. Choose a writable data directory and an IPC namespace for the runtime.
2. Call `felrax_runtime_start` and check for a null handle before continuing.
3. If you host plugins, register each ID and capability policy with
   `felrax_runtime_register_plugin` before allowing clients to connect.
4. Close plugin sessions and stop using the handle before calling
   `felrax_runtime_stop`. See [Host lifetimes](host-lifecycle.md) for shutdown details.

## Web

Install the release candidate with `npm install @felrax/wasm-sdk-web@next`.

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

See [Browser support](browser.md) for origin storage and relay connectivity.


## Map tasks in a hosted view

The native UI exposes `felrax_native_ui_open_tasks` for opening the task
browser on a specific map view. Call it on the UI thread with the live native
UI handle. Mode 0 browses, 1 opens a new task, and 2 waits for a map location
before opening the editor. Pass an optional UTF-8 external reference to scope
the browser or prefill the new task. A failure leaves any current edit intact;
read `felrax_runtime_last_error` for the reason.

The plugin API also supports `listMapTasks` and `openMapTasks`. Use the native
view entry point when the host has multiple map views and the request must
open on a particular view. See [Build a plugin](plugins.md) for task storage,
sharing and revision behavior.

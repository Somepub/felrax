# Felrax Android WebView runtime

This Android library packages the Felrax canvas, native runtime, Plugin API bus, and network engine
as an embeddable `View`. The runtime uses the embedding application's private storage, so it has an
identity and profile independent from the native Felrax application. Its foreground service keeps
the native runtime and network transport alive while the WebView is paused or the screen is off.

Add the module in this repository with:

```kotlin
implementation(project(":webview-runtime"))
```

Then create and start the view:

```kotlin
val felrax = FelraxWebView(context)
felrax.start("https://felrax.example.com")
setContentView(felrax)
```

The URL host configures the embedded gRPC network engine; an explicit port is honored and port
`50051` is used otherwise.

Only `:webview-runtime` is imported by the app; its runtime and SDK dependencies are transitive.
When published to a Maven repository, the equivalent is one Gradle dependency on the
`felrax-webview-runtime` artifact.

Publish the development artifacts to `android/build/repository` with:

```text
gradlew :sdk:publishReleasePublicationToFelraxRepository \
        :runtime:publishReleasePublicationToFelraxRepository \
        :webview-runtime:publishReleasePublicationToFelraxRepository
```

A third-party project then needs only:

```kotlin
implementation("ee.felrax:felrax-webview-runtime:1.0.0")
```

JavaScript plugins use the normal Felrax Plugin API. A host app may inject an ES module after
calling `start`:

```kotlin
felrax.loadJavaScriptPlugin(
    "https://appassets.androidplatform.net/assets/my-felrax-plugin.js"
)
```

The module connects through `FelraxPlugin` and `detectFelraxHost` with its own ID and requested
capabilities, and receives its own session. `felrax.internal.webview` is an internal canvas bridge and is not
displayed as a user plugin.

Third-party web projects can depend on `@felrax/wasm-sdk-web` and import `FelraxPlugin` from
`@felrax/wasm-sdk-web/plugin` plus `detectFelraxHost` from `@felrax/wasm-sdk-web/host`.

```js
import { FelraxPlugin } from "@felrax/wasm-sdk-web/plugin";
import { detectFelraxHost } from "@felrax/wasm-sdk-web/host";

export default async function () {
  const plugin = await FelraxPlugin.connect({
    id: "com.example.felrax.plugin",
    name: "Example Felrax Plugin",
    version: "1.0.0",
    capabilities: ["groups.read", "map.objects.read"],
  }, detectFelraxHost());
  await plugin.subscribe({ groups: true, mapObjects: true });
}
```

Call `felrax.close()` when the owning Activity or Fragment view is destroyed. The generated AAR is
written to `webview-runtime/build/outputs/aar/`.

If the third-party application already owns a foreground service, suppress the Felrax runtime
notification and let that service keep the application process alive:

```kotlin
felrax.start(serverUrl, FelraxKeepAlive.HOST_APP)
```

The host service must actually remain foreground while background networking is required. Android
does not provide a reliable notification-free substitute for long-running screen-off work. The
embedded Felrax network service detects that it is in the same application and does not create a
second notification.

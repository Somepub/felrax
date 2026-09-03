# Felrax Android WebView SDK

The public Android WebView integration is one Gradle dependency:

```kotlin
implementation("ee.felrax:felrax-android-sdk:1.0.0")
```

Add WebAssembly to the consuming application's uncompressed resources:

```kotlin
android { androidResources { noCompress += "wasm" } }
```

The protocol, native runtime, network engine, Plugin API and WebView canvas are internal parts of
that SDK. Applications do not need to start a Felrax Activity or use the example service.

## Build the local SDK

From the repository root:

```shell
felrax build android --release
```

The CLI builds the WebView SDK and publishes the public SDK plus its internal Maven components to
`android/build/repository`. The same publication can be run directly from `android`:

```shell
./gradlew :sdk:publishReleasePublicationToFelraxRepository \
          :runtime:publishReleasePublicationToFelraxRepository \
          :webview-runtime:publishReleasePublicationToFelraxRepository
```

A local host can resolve it with:

```kotlin
repositories { maven { url = uri("../build/repository") } }
dependencies { implementation("ee.felrax:felrax-android-sdk:1.0.0") }
```

## Runtime ownership

Start the process runtime from an application component:

```kotlin
val runtime = FelraxRuntime.start(
    applicationContext,
    FelraxConfig(FelraxRestTransport("https://felrax.example.com")),
)
```

An application that already has a foreground service can own the runtime directly:

```kotlin
class IcpService : Service() {
    private lateinit var felrax: FelraxRuntimeHandle

    override fun onCreate() {
        super.onCreate()
        felrax = FelraxRuntime.start(
            this,
            FelraxConfig(IcpTransport(icpClient)),
        )
    }
}
```

The SDK does not require the host to use `FelraxRuntimeService`, a notification, or a wake lock.
The host service owns those lifecycle and background-execution decisions. The supplied generic
service is available for the example app; a third-party app can instead attach Felrax to its own
service.

`FelraxTransport` is the only network boundary. It receives complete protobuf envelopes from
Felrax through `send` and gives complete inbound envelopes back through
`FelraxTransportSession.receive`. A custom ICP HTTP/WebSocket implementation belongs in the host
application and can keep its socket, cursor and retry policy in the host service:

```kotlin
class IcpTransport(private val client: IcpClient) : FelraxTransport {
    override val id = "icp"
    private lateinit var session: FelraxTransportSession

    override fun start(session: FelraxTransportSession) {
        this.session = session
        client.onEnvelope { bytes -> session.receive(bytes, FelraxIngressSource.STREAM) }
        client.connect { session.connected() }
    }

    override fun send(envelope: ByteArray) = client.send(envelope)
    override fun close() = client.close()
}
```

Attach a canvas to the same process runtime:

```kotlin
val felraxView = FelraxWebView(this)
felraxView.start(runtime = FelraxRuntime.current())
setContentView(felraxView)
```

For a WebView-only host that wants the runtime to survive UI recreation, start
`FelraxRuntimeService` from the host's foreground service and call the canvas with
`startRuntime = false`. The SDK bus forwards requests and event subscriptions to that
runtime process; the host does not start a second Rust runtime:

```kotlin
ContextCompat.startForegroundService(
    this,
    Intent(this, FelraxRuntimeService::class.java)
        .putExtra(FelraxRuntimeService.EXTRA_SERVER_URL, endpoint),
)
felraxView.start(serverUrl = endpoint, startRuntime = false)
```

The example WebView application uses this mode and declares the runtime service in
the `:runtime` process. A host that owns its own service can keep using
`FelraxRuntime.start(...)` in that service instead.

Calling `FelraxWebView.start()` without a handle starts or reuses the process runtime with
`FelraxRestTransport`. Hosted JavaScript never starts another transport; browser-owned transport
is available only when the canvas runs in a regular standalone browser.

Each embedding application uses its own private files and Android Keystore identity. It does not
share the native Felrax application's profile.

JavaScript plugins use the normal Felrax Plugin API:

```kotlin
felraxView.loadJavaScriptPlugin(
    "https://appassets.androidplatform.net/assets/my-felrax-plugin.js"
)
```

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

Call `felraxView.close()` when the owning Activity or Fragment view is destroyed. This detaches the
canvas; the process runtime remains owned by the application component that started it.

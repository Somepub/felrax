# Felrax Android SDK

The public Android integration is one Gradle dependency:

```kotlin
implementation("ee.felrax:felrax-android-sdk:1.0.0")
```

The protocol, native runtime, network engine, Plugin API and WebView canvas are internal parts of
that SDK. Applications do not start a Felrax Activity or Felrax service.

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

Felrax does not create a service, notification or wake lock. The host service is responsible for
its own foreground notification and for keeping the application process awake when continuous
screen-off networking is required.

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

The supplied `FelraxRestTransport` is used by the Felrax Android WebView app. The native Felrax
Android app continues to use its gRPC network plugin. Hosted JavaScript never starts another
transport; browser-owned transport is available only when the canvas runs in a regular standalone
browser.

Attach a canvas to the same process runtime:

```kotlin
val felraxView = FelraxWebView(this)
felraxView.start(runtime = FelraxRuntime.current())
setContentView(felraxView)
```

Calling `FelraxWebView.start()` without a handle starts or reuses the process runtime with
`FelraxRestTransport`. It still does not create a service.

Each embedding application uses its own private files and Android Keystore identity. It does not
share the native Felrax application's profile.

Publish the SDK and its internal Maven components to `android/build/repository` with:

```text
gradlew :sdk:publishReleasePublicationToFelraxRepository \
        :runtime:publishReleasePublicationToFelraxRepository \
        :webview-runtime:publishReleasePublicationToFelraxRepository
```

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

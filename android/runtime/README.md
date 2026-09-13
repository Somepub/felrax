# Felrax Android runtime

This library owns the reusable Android host runtime. It contains the JNI entry points,
Android location adapter, profile protection, plugin discovery, and bus service used by both
the native Felrax application and WebView hosts.

Host applications own their lifecycle. They decide whether the runtime is attached to a
foreground service, an existing application service, or only the foreground UI:

```kotlin
val runtime = FelraxRuntime.start(
    applicationContext,
    FelraxConfig(FelraxRestTransport("https://felrax.example.com")),
)
```

`android/app` contains only the native Felrax application UI and its optional services.
`android/webview-runtime` contains only the WebView canvas and JavaScript bridge; it depends on
this library instead of copying Android application sources.

The full native SDK is published locally by `felrax build android --release`. Hosts consume one
dependency, `ee.felrax:felrax-android-sdk:0.1.0-beta1`; its native host, runtime, camera, IME and
Plugin API artifacts resolve transitively. WebView is a separate opt-in artifact. Plugin authors can consume
`ee.felrax:felrax-android-plugin-api:0.1.0-beta1` directly. Plugin events use the Binder subscription
callback; there is no public polling API.
Hosts that keep location running while the app is backgrounded must request the location and
notification permissions required by their Android target, including background location where
the platform requires it.

For hosts that own the service lifecycle, use the SDK host wrapper instead of constructing
service intents or Binder connections directly:

```kotlin
import android.os.Binder

val uiLeaseToken = Binder()
val host = FelraxRuntimeHost(this)
host.start(
    serverUrl = "https://felrax.example.com",
    uiToken = uiLeaseToken,
    onError = { error -> Log.e("Felrax", "Runtime unavailable", error) },
)

override fun onDestroy() {
    host.close()
    super.onDestroy()
}
```

The wrapper reconnects after a runtime process death and releases the UI lease when the host
is destroyed. A host can call `startService()` without a UI token when only a background runtime
is needed.

The full native SDK exposes an embeddable map view for Compose and classic Android layouts:

```kotlin
AndroidView(
    modifier = Modifier.fillMaxSize(),
    factory = { context -> FelraxMapView(context) },
    onRelease = FelraxMapView::close,
)
```

Start `FelraxRuntime` before adding the view. It uses the running runtime and its attached
transport while keeping the host activity and navigation intact.

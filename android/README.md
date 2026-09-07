This example app demonstrates how to run Galileo map as a Rust app on Android.

The Android integration is split into thin host modules:

```text
runtime/          shared Felrax runtime, JNI, location, profile protection and bus
sdk/              shared Plugin API, AIDL and protobuf bindings
camera/           optional camera capture, H.264 transport and QR scanning
native-host/      shared NativeActivity lifecycle, recovery and runtime host glue
webview-runtime/  WebView canvas and JavaScript bridge
felrax-android/   public one-coordinate Maven facade
app/              native Felrax application UI and app-owned services
webview/           WebView example application
native-webview/    separate native-map + WebView-navigation example application
```

These are separate applications. `app` is the native Felrax application; `webview` is a
host-owned WebView sample with a small Chat/Config/Settings/Map navigation bar above the canvas.
The separate `native-webview` app is the combined sample with native egui/Galileo underneath a
host WebView navigation bar. Use the matching Gradle task or CLI target to install one:

```shell
felrax start --android
felrax start --android --webview
felrax start --android --native-webview
```

The native host sample consumes the full native Maven facade. The standalone WebView sample uses
the separate opt-in WebView artifact. Neither imports internal Felrax Gradle projects.

To run the example install Android Studio with NDK.

Then to build the rust part:

```shell
# Install Cargo NDK
cargo install cargo-ndk

# Install android targets
rustup target add \
    aarch64-linux-android \
    armv7-linux-androideabi \
    x86_64-linux-android \
    i686-linux-android

# Export NDK location. The location and version number on your system may differ from the bellow
export ANDROID_NDK_HOME=~/Android/Sdk/ndk/30.0.14904198/

# Build the Rust JNI library. This copies the final library into the shared runtime module used
# by both native and WebView hosts.
cd ..
.\build-rust.ps1

# Release build:
.\build-rust.ps1 -Release
```

Build and publish the default full native SDK with:

```shell
cd android
felrax build android --release
```

The full SDK contains the plugin API, runtime and native UI:

```kotlin
implementation("ee.felrax:felrax-android-sdk:0.1.0-beta1")
```

Embed the native map inside an existing host activity:

```kotlin
@Composable
fun MapScreen() {
    AndroidView(
        modifier = Modifier.fillMaxSize(),
        factory = { context -> FelraxMapView(context) },
        onRelease = FelraxMapView::close,
    )
}
```

Start `FelraxRuntime` with the REST endpoint or your own transport before showing the view. The
map stays inside the view bounds and does not replace the host activity or its navigation.

Available products:

```shell
felrax build android --release --plugin
felrax build android --release --full
felrax build android --release --webview
felrax build android --release --all
```

The plugin-only coordinate is `ee.felrax:felrax-android-plugin-api:0.1.0-beta1`. WebView is not
compiled into the default full SDK; request it separately as
`ee.felrax:felrax-android-webview:0.1.0-beta1`.

From `android/`, use `publishAndroidPluginSdk`, `publishAndroidFullSdk`, or
`publishAndroidWebViewSdk`. `publishAndroidSdk` aliases the default full native SDK.

After that you can run the application from the Android Studio.

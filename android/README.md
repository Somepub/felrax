This example app demonstrates how to run Galileo map as a Rust app on Android.

The Android integration is split into thin host modules:

```text
runtime/          shared Felrax runtime, JNI, location, profile protection and bus
sdk/              shared Plugin API, AIDL and protobuf bindings
camera/           optional camera capture, H.264 transport and QR scanning
webview-runtime/  WebView canvas and JavaScript bridge
app/              native Felrax application UI and app-owned services
webview/           WebView example application
```

`app` and `webview` consume the same runtime and SDK implementation. The WebView build does not
copy source files from `app`; a third-party host uses the single public
`ee.felrax:felrax-android-sdk` dependency and attaches the runtime to its own lifecycle/service.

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

For the WebView example and third-party integration, build and publish the local SDK first:

```shell
cd android
felrax build android --release
```

The CLI builds the WebView SDK, publishes the public SDK plus its runtime and Plugin API Maven
components to `android/build/repository`, and then the example resolves it as:

```kotlin
implementation("ee.felrax:felrax-android-sdk:1.0.0")
```

The same publication can be run directly with Gradle:

```shell
./gradlew :sdk:publishReleasePublicationToFelraxRepository \
          :runtime:publishReleasePublicationToFelraxRepository \
          :webview-runtime:publishReleasePublicationToFelraxRepository
```

After that you can run the application from the Android Studio.

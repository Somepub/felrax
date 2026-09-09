# Android integration demos

This repository contains three independent applications. Each has its own Activity, profile,
WebView, and process runtime:

| Demo | Gradle module | Application ID | UI |
| --- | --- | --- | --- |
| Native Felrax | `:app` | `ee.felrax.android` | Native `egui`/Galileo map and Felrax panels |
| WebView host | `:webview` | `ee.felrax.android.webview` | Host WebView with HTML/JavaScript navigation and Felrax canvas |
| Native + WebView host | `:native-webview` | `ee.felrax.android.nativewebview` | Native `egui`/Galileo map with a WebView navigation bar |

Install the native application or either Maven-consumer sample:

```shell
felrax start --android
felrax start --android --webview
felrax start --android --native-webview
```

Build the native application without installing:

```shell
./gradlew assembleAndroidDemos
```

The combined demo keeps the native map underneath a host-owned WebView navigation surface. Its
Chat/Config/Settings pages are opaque WebView pages; Map makes the native egui/Galileo surface
visible. It starts the same runtime with the configured REST endpoint, so it is not a Galileo-only
mock. The combined sample has one dependency on
`ee.felrax:felrax-android-sdk:0.1.0-beta1`; the standalone WebView sample has one dependency on
`ee.felrax:felrax-android-webview:0.1.0-beta1`. The CLI publishes the appropriate coordinate
before compiling each sample.

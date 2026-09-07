plugins {
    id("com.android.library") version "8.13.0" apply false
    id("com.android.application") version "8.13.0" apply false
    id("org.jetbrains.kotlin.android") version "2.3.0" apply false
    id("com.google.protobuf") version "0.9.5" apply false
}

allprojects {
    group = "ee.felrax"
    version = providers.environmentVariable("FELRAX_VERSION").orElse("0.1.0-beta1").get()
}

tasks.register("publishAndroidPluginSdk") {
    group = "felrax sdk"
    description = "Publish the plugin-only Felrax Android SDK to the local Maven repository"
    dependsOn(":sdk:publishReleasePublicationToFelraxRepository")
}

tasks.register("publishAndroidFullSdk") {
    group = "felrax sdk"
    description = "Publish the Felrax runtime and native UI SDK to the local Maven repository"
    dependsOn(
        ":sdk:publishReleasePublicationToFelraxRepository",
        ":ime-glue:publishReleasePublicationToFelraxRepository",
        ":camera:publishReleasePublicationToFelraxRepository",
        ":runtime:publishReleasePublicationToFelraxRepository",
        ":native-host:publishReleasePublicationToFelraxRepository",
        ":felrax-android:publishReleasePublicationToFelraxRepository",
    )
}

tasks.register("publishAndroidWebViewSdk") {
    group = "felrax sdk"
    description = "Publish the optional Felrax Android WebView SDK to the local Maven repository"
    dependsOn(
        ":sdk:publishReleasePublicationToFelraxRepository",
        ":ime-glue:publishReleasePublicationToFelraxRepository",
        ":runtime:publishReleasePublicationToFelraxRepository",
        ":webview-runtime:publishReleasePublicationToFelraxRepository",
    )
}

tasks.register("publishAndroidSdk") {
    group = "felrax sdk"
    description = "Publish the default full native Felrax Android SDK"
    dependsOn("publishAndroidFullSdk")
}

tasks.register("publishAllAndroidSdks") {
    group = "felrax sdk"
    description = "Publish plugin, full native and optional WebView Android SDKs"
    dependsOn("publishAndroidFullSdk", "publishAndroidWebViewSdk")
}

tasks.register("installAndroidNativeDemo") {
    group = "felrax demos"
    description = "Build and install the native egui/Galileo Felrax demo"
    dependsOn(":app:installDebug")
}

tasks.register("installAndroidWebViewDemo") {
    group = "felrax demos"
    description = "Build and install the WebView Felrax demo from the locally published SDK"
    dependsOn(":webview:installDebug")
}

tasks.register("installAndroidNativeWebViewDemo") {
    group = "felrax demos"
    description = "Build and install the native/WebView demo from the locally published SDK"
    dependsOn(":native-webview:installDebug")
}

tasks.register("assembleAndroidDemos") {
    group = "felrax demos"
    description = "Assemble all Felrax Android applications"
    dependsOn(":app:assembleDebug", ":webview:assembleDebug", ":native-webview:assembleDebug")
}

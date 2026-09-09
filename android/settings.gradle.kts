pluginManagement {
    repositories {
        maven { url = uri(settingsDir.resolve("build/repository")) }
        google()
        mavenCentral()
        gradlePluginPortal()
    }
    plugins {
        id("com.android.application") version "8.13.0"
        id("com.android.library") version "8.13.0"
        id("org.jetbrains.kotlin.android") version "2.3.0"
        id("org.mozilla.rust-android-gradle.rust-android") version "0.9.6"
        id("org.gradle.toolchains.foojay-resolver-convention") version "1.0.0"
    }
}

plugins {
    id("org.gradle.toolchains.foojay-resolver-convention")
}

dependencyResolutionManagement {
    repositoriesMode.set(RepositoriesMode.FAIL_ON_PROJECT_REPOS)
    repositories {
        maven { url = uri(settingsDir.resolve("build/repository")) }
        google()
        mavenCentral()
    }
}

rootProject.name = "Felrax"
include(":app")
include(":sdk")
include(":ime-glue")
include(":webview")
include(":native-webview")
include(":native-host")
include(":webview-runtime")
include(":runtime")
include(":camera")
include(":felrax-android")


plugins {
    id("com.android.library")
    id("org.jetbrains.kotlin.android")
    id("com.squareup.wire")
}

android {
    namespace = "ee.felrax.sdk"
    compileSdk = 34


    defaultConfig {
        minSdk = 26
    }

    buildFeatures {
        aidl = true
    }

    sourceSets {
        getByName("main") {
            aidl.srcDirs("src/main/aidl")

        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_11
        targetCompatibility = JavaVersion.VERSION_11
    }
}

wire {
    kotlin {
        android = true
    }
}

dependencies {
    implementation("com.squareup.wire:wire-runtime:6.0.0-alpha02")
}

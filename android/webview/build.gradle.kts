plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
}

tasks.register("prepareKotlinBuildScriptModel") {}

android {
    namespace = "ee.felrax.android.webview"
    compileSdk = 34

    defaultConfig {
        applicationId = "ee.felrax.android.webview"
        minSdk = 26
        targetSdk = 34
        versionCode = 1
        versionName = "1.0"
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_11
        targetCompatibility = JavaVersion.VERSION_11
    }

    sourceSets {
        getByName("main") {
            assets.srcDir("../react/dist")
        }
    }

    kotlin {
        compilerOptions {
            jvmTarget.set(org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_11)
        }
    }
}

dependencies {
    implementation("androidx.appcompat:appcompat:1.7.0")
}

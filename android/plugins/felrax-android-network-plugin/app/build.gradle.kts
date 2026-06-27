plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
}

android {
    namespace = "com.felrax.networkplugin"
    compileSdk = 34

    defaultConfig {
        applicationId = "com.felrax.networkplugin"
        minSdk = 26
        targetSdk = 34
        versionCode = 1
        versionName = "1.0"
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_11
        targetCompatibility = JavaVersion.VERSION_11
    }

    kotlin {
        compilerOptions {
            jvmTarget.set(org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_11)
        }
    }
}

dependencies {
    implementation(files("libs/felrax-sdk.aar"))

    implementation("io.grpc:grpc-okhttp:1.78.0")
    implementation("io.grpc:grpc-protobuf-lite:1.78.0")
    implementation("io.grpc:grpc-stub:1.78.0")
    implementation("com.google.protobuf:protobuf-javalite:4.33.4")
}

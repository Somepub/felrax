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
    kotlinOptions {
        jvmTarget = "11"
    }
}

dependencies {
    implementation(files("libs/felrax-sdk.aar"))
    implementation("com.google.protobuf:protobuf-javalite:3.25.3")
}

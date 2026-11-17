plugins {
    id("com.android.application")
}

tasks.register("prepareKotlinBuildScriptModel") {}

android {
    namespace = "app.felrax.webview"
    compileSdk = 37

    defaultConfig {
        applicationId = "app.felrax.webview"
        minSdk = 24
        targetSdk = 37
        versionCode = 1
        versionName = project.version.toString()
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    kotlin.compilerOptions {
        jvmTarget.set(org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17)
    }
}

dependencies {
    implementation("ee.felrax:felrax-android-webview:${rootProject.version}")
    implementation(libs.androidx.appcompat)
}

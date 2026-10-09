plugins {
    id("com.android.application")
}

tasks.register("prepareKotlinBuildScriptModel") {}

android {
    namespace = "ee.felrax.android.webview"
    compileSdk = 37

    defaultConfig {
        applicationId = "ee.felrax.android.webview"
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
    implementation("io.github.somepub:felrax-android-webview:${rootProject.version}")
    implementation(libs.androidx.appcompat)
}

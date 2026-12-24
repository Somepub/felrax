import org.jetbrains.kotlin.gradle.dsl.JvmTarget

plugins {
    id("com.android.application")
}

val generatedThirdPartyNotices = layout.buildDirectory.dir("generated/assets/third-party-notices")
val copyThirdPartyNotices = tasks.register<Copy>("copyThirdPartyNotices") {
    from(rootProject.file("../LICENSE"))
    from(rootProject.file("../THIRD_PARTY_NOTICES.md"))
    from(rootProject.file("../third_party_licenses")) {
        into("third_party_licenses")
    }
    into(generatedThirdPartyNotices)
}

android {
    namespace = "app.felrax"
    compileSdk = 37

    defaultConfig {
        applicationId = "app.felrax"
        minSdk = 24
        targetSdk = 37
        versionCode = providers.gradleProperty("androidVersionCode").orNull?.toIntOrNull() ?: 1
        versionName = providers.gradleProperty("felraxVersion").orElse(project.version.toString()).get()

    }

    splits {
        abi {
            isEnable = true
            reset()
            include("arm64-v8a", "armeabi-v7a", "x86_64", "x86")
            isUniversalApk = true
        }
    }

    sourceSets {
        getByName("main") {
            jniLibs.directories.clear()
            assets.directories.add(generatedThirdPartyNotices.get().asFile.absolutePath)
        }
    }

    val releaseKeystore = providers.environmentVariable("FELRAX_ANDROID_KEYSTORE").orNull
    if (!releaseKeystore.isNullOrBlank()) {
        signingConfigs {
            create("release") {
                storeFile = file(releaseKeystore)
                storePassword = providers.environmentVariable("FELRAX_ANDROID_STORE_PASSWORD").orNull
                keyAlias = providers.environmentVariable("FELRAX_ANDROID_KEY_ALIAS").orNull
                keyPassword = providers.environmentVariable("FELRAX_ANDROID_KEY_PASSWORD").orNull
            }
        }
    }

    buildTypes {
        release {
            isMinifyEnabled = true
            signingConfig = signingConfigs.findByName("release")
            proguardFiles(
                    getDefaultProguardFile("proguard-android-optimize.txt"),
                    "proguard-rules.pro"
            )
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    kotlin {
        compilerOptions {
            jvmTarget.set(JvmTarget.JVM_17)
        }
    }

    packaging {
        resources { excludes += "/META-INF/{AL2.0,LGPL2.1}" }
    }
}

tasks.named("preBuild").configure {
    dependsOn(copyThirdPartyNotices)
}

dependencies {
    implementation(project(":native-host"))
    constraints {
        implementation(libs.androidx.fragment)
    }
}

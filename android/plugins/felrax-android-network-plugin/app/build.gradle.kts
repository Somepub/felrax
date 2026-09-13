import org.gradle.api.tasks.Exec
import org.gradle.api.tasks.TaskProvider

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
}

android {
    namespace = "com.felrax.networkplugin"
    compileSdk = 34
    ndkVersion = "30.0.14904198"

    sourceSets {
        getByName("main") {
            jniLibs.srcDir("src/main/jniLibs")
        }
    }

    defaultConfig {
        applicationId = "com.felrax.networkplugin"
        minSdk = 24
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
    val felraxVersion = providers.environmentVariable("FELRAX_VERSION").orElse("0.1.0-beta1")
    implementation("ee.felrax:felrax-android-plugin-api:${felraxVersion.get()}")

    implementation("com.google.protobuf:protobuf-javalite:4.33.4")
}

val felraxAndroidRoot = rootProject.rootDir.resolve("../..").canonicalFile
val felraxRepositoryRoot = felraxAndroidRoot.parentFile

fun registerNetworkEngineBuild(variant: String, release: Boolean): TaskProvider<Exec> {
    val taskVariant = variant.replaceFirstChar(Char::uppercaseChar)
    return tasks.register<Exec>("buildNetworkEngine$taskVariant") {
        workingDir = felraxRepositoryRoot
        val args = mutableListOf(
            "cargo",
            "ndk",
            "-t",
            "arm64-v8a",
            "build",
            "-p",
            "felrax-android-network-engine"
        )
        if (release) args += "--release"
        commandLine(args)

        inputs.files(
            felraxRepositoryRoot.resolve("Cargo.toml"),
            felraxRepositoryRoot.resolve("Cargo.lock")
        )
        inputs.dir(felraxRepositoryRoot.resolve("proto"))
        inputs.dir(felraxRepositoryRoot.resolve("crates/felrax-network-engine"))
        inputs.dir(felraxRepositoryRoot.resolve("crates/felrax-network-plugin"))
        inputs.dir(felraxRepositoryRoot.resolve("android/plugins/felrax-android-network-plugin/rust"))

        val profile = if (release) "release" else "debug"
        val source = felraxRepositoryRoot.resolve(
            "target/aarch64-linux-android/$profile/libfelrax_android_network_engine.so"
        )
        outputs.file(source)
        doLast {
            check(source.isFile) { "Android network engine build did not produce $source" }
            val destination = layout.projectDirectory
                .file("src/main/jniLibs/arm64-v8a/libfelrax_android_network_engine.so")
                .asFile
            destination.parentFile.mkdirs()
            source.copyTo(destination, overwrite = true)
        }
    }
}

val buildNetworkEngineDebug = registerNetworkEngineBuild("debug", false)
val buildNetworkEngineRelease = registerNetworkEngineBuild("release", true)

tasks.configureEach {
    when (name) {
        "preDebugBuild" -> dependsOn(buildNetworkEngineDebug)
        "preReleaseBuild" -> dependsOn(buildNetworkEngineRelease)
    }
}

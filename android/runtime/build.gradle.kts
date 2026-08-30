import org.jetbrains.kotlin.gradle.dsl.JvmTarget
import org.gradle.api.tasks.Exec
import org.gradle.api.tasks.Sync
import org.gradle.api.publish.maven.MavenPublication

plugins {
    id("com.android.library")
    id("org.jetbrains.kotlin.android")
    id("maven-publish")
}

android {
    namespace = "ee.felrax.runtime"
    compileSdk = 36

    defaultConfig {
        minSdk = 24
        targetSdk = 34
    }

    sourceSets.getByName("main") {
        jniLibs.srcDir(rootProject.file("app/src/main/jniLibs"))
        jniLibs.srcDir("src/main/jniLibs")
        java.srcDir(
            rootProject.file("plugins/felrax-android-network-plugin/app/src/main/java")
        )
        java.include("ee/felrax/networkplugin/**")
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_11
        targetCompatibility = JavaVersion.VERSION_11
    }

    kotlin.compilerOptions { jvmTarget.set(JvmTarget.JVM_11) }
    publishing { singleVariant("release") { withSourcesJar() } }
}

afterEvaluate {
    publishing {
        publications {
            create<MavenPublication>("release") {
                from(components["release"])
                groupId = "ee.felrax"
                artifactId = "felrax-android-internal-runtime"
                version = "1.0.0"
            }
        }
        repositories {
            maven { name = "felrax"; url = uri(rootProject.layout.buildDirectory.dir("repository")) }
        }
    }
}

val sharedRuntimeSources = layout.buildDirectory.dir("generated/shared-runtime-sources")
val syncSharedRuntimeSources = tasks.register<Sync>("syncSharedRuntimeSources") {
    from(rootProject.file("app/src/main/java"))
    include(
        "ee/felrax/android/LocationProvider.kt",
        "ee/felrax/android/Plugin.kt",
        "ee/felrax/android/PluginDiscovery.kt",
        "ee/felrax/android/ProfileProtection.kt",
        "ee/felrax/android/ipc/FelraxBusService.kt",
    )
    into(sharedRuntimeSources)
}

android.sourceSets.getByName("main").java.srcDir(sharedRuntimeSources)

val repositoryRoot = rootProject.projectDir.parentFile
val felraxAndroidAbi = System.getenv("FELRAX_ANDROID_ABI") ?: "arm64-v8a"
val felraxRustTarget = when (felraxAndroidAbi) {
    "x86_64" -> "x86_64-linux-android"
    "x86" -> "i686-linux-android"
    else -> "aarch64-linux-android"
}

fun registerNetworkEngineBuild(variant: String, release: Boolean) =
    tasks.register<Exec>("buildEmbeddedNetworkEngine${variant.replaceFirstChar(Char::uppercaseChar)}") {
        workingDir = repositoryRoot
        val arguments = mutableListOf(
            "cargo", "ndk", "-t", felraxAndroidAbi, "build",
            "-p", "felrax-android-network-engine",
        )
        if (release) arguments += "--release"
        commandLine(arguments)
        inputs.files(repositoryRoot.resolve("Cargo.toml"), repositoryRoot.resolve("Cargo.lock"))
        inputs.property("androidAbi", felraxAndroidAbi)
        inputs.dir(repositoryRoot.resolve("proto"))
        inputs.dir(repositoryRoot.resolve("crates/felrax-network-engine"))
        inputs.dir(repositoryRoot.resolve("crates/felrax-network-plugin"))
        inputs.dir(repositoryRoot.resolve("android/plugins/felrax-android-network-plugin/rust"))
        val profile = if (release) "release" else "debug"
        val source = repositoryRoot.resolve(
            "target/$felraxRustTarget/$profile/libfelrax_android_network_engine.so"
        )
        outputs.file(source)
        doLast {
            check(source.isFile) { "Android network engine build did not produce $source" }
            val destination = layout.projectDirectory.file(
                "src/main/jniLibs/$felraxAndroidAbi/libfelrax_android_network_engine.so"
            ).asFile
            destination.parentFile.mkdirs()
            source.copyTo(destination, overwrite = true)
        }
    }

val buildEmbeddedNetworkEngineDebug = registerNetworkEngineBuild("debug", false)
val buildEmbeddedNetworkEngineRelease = registerNetworkEngineBuild("release", true)

tasks.configureEach {
    when (name) {
        "preDebugBuild" -> dependsOn(":app:buildRustDebug", buildEmbeddedNetworkEngineDebug)
        "preReleaseBuild" -> dependsOn(":app:buildRustRelease", buildEmbeddedNetworkEngineRelease)
        "compileDebugKotlin", "compileReleaseKotlin" -> dependsOn(syncSharedRuntimeSources)
    }
}

dependencies {
    api(project(":sdk"))
    implementation("androidx.core:core-ktx:1.13.1")
    implementation("com.google.protobuf:protobuf-javalite:4.33.4")
}

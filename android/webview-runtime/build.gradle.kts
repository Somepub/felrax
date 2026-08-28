import com.google.protobuf.gradle.*
import org.gradle.api.publish.maven.MavenPublication
import org.gradle.api.tasks.Exec
import org.gradle.api.tasks.Sync

// This module is the single published Felrax Android SDK artifact. It compiles the
// sources of :sdk and :runtime alongside its own rather than depending on them, so
// that consumers need exactly one AAR. :sdk and :runtime remain the canonical source
// locations and are still buildable on their own.
plugins {
    id("com.android.library")
    id("org.jetbrains.kotlin.android")
    id("com.google.protobuf")
    id("maven-publish")
}

val protoSrcDir = project.rootDir.resolve("../proto")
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

android {
    namespace = "ee.felrax.webview"
    compileSdk = 36

    defaultConfig { minSdk = 24 }

    buildFeatures { aidl = true }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_11
        targetCompatibility = JavaVersion.VERSION_11
    }

    sourceSets.getByName("main") {
        java.srcDir(rootProject.file("sdk/src/main/java"))
        java.srcDir(rootProject.file("runtime/src/main/java"))
        java.srcDir(sharedRuntimeSources)
        aidl.srcDir(rootProject.file("sdk/src/main/aidl"))
        proto { srcDir(protoSrcDir) }
        jniLibs.srcDir(rootProject.file("app/src/main/jniLibs"))
        assets.srcDir(rootProject.projectDir.resolve("../web/felrax-web/dist"))
    }

    kotlin.compilerOptions {
        jvmTarget.set(org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_11)
    }

    publishing { singleVariant("release") { withSourcesJar() } }
}

protobuf {
    protoc {
        artifact = "com.google.protobuf:protoc:4.33.4"
    }
    plugins {
        create("grpc") {
            artifact = "io.grpc:protoc-gen-grpc-java:1.78.0"
        }
    }
    generateProtoTasks {
        all().configureEach {
            builtins {
                create("java") {
                    option("lite")
                }
            }
            plugins {
                create("grpc") {
                    option("lite")
                }
            }
        }
    }
}

afterEvaluate {
    publishing {
        publications {
            create<MavenPublication>("release") {
                from(components["release"])
                groupId = "ee.felrax"
                artifactId = "felrax-android-sdk"
                version = "1.0.0"
            }
        }
        repositories {
            maven { name = "felrax"; url = uri(rootProject.layout.buildDirectory.dir("repository")) }
        }
    }
}

dependencies {
    api("androidx.core:core-ktx:1.13.1")
    api("androidx.webkit:webkit:1.13.0")
    api("com.google.protobuf:protobuf-javalite:4.33.4")
    api("io.grpc:grpc-protobuf-lite:1.78.0")
    api("io.grpc:grpc-stub:1.78.0")
    api("io.grpc:grpc-okhttp:1.78.0")
}

val repositoryDir = rootProject.projectDir.resolve("..")
val webProjectDir = repositoryDir.resolve("web/felrax-web")
val wasmCrateDir = repositoryDir.resolve("crates/felrax-wasm-sdk")
val wasmTarget = repositoryDir.resolve(
    "target/wasm32-unknown-unknown/wasm-dev/felrax_wasm_sdk.wasm"
)

val buildWasmCanvas = tasks.register<Exec>("buildWasmCanvas") {
    dependsOn(":app:prepareImeDexDebug")
    workingDir = repositoryDir
    commandLine(
        "cargo", "build", "-p", "felrax-wasm-sdk",
        "--target", "wasm32-unknown-unknown", "--profile", "wasm-dev",
    )
    inputs.files(repositoryDir.resolve("Cargo.toml"), repositoryDir.resolve("Cargo.lock"))
    inputs.dir(repositoryDir.resolve("crates/felrax-core/src"))
    inputs.dir(repositoryDir.resolve("crates/felrax-egui/src"))
    inputs.dir(wasmCrateDir.resolve("src"))
    inputs.files(repositoryDir.resolve("galileo/Cargo.toml"), repositoryDir.resolve("galileo/Cargo.lock"))
    inputs.dir(repositoryDir.resolve("galileo/galileo/src"))
    inputs.dir(repositoryDir.resolve("galileo/galileo-egui/src"))
    inputs.dir(repositoryDir.resolve("galileo/galileo-types/src"))
    inputs.dir(repositoryDir.resolve("proto"))
    outputs.file(wasmTarget)
}

val bindWasmCanvas = tasks.register<Exec>("bindWasmCanvas") {
    dependsOn(buildWasmCanvas)
    workingDir = repositoryDir
    commandLine(
        "wasm-bindgen", wasmTarget.absolutePath, "--target", "web",
        "--out-dir", wasmCrateDir.resolve("pkg").absolutePath,
        "--out-name", "felrax_wasm_sdk", "--remove-name-section",
        "--remove-producers-section",
    )
    inputs.file(wasmTarget)
    outputs.files(
        wasmCrateDir.resolve("pkg/felrax_wasm_sdk.js"),
        wasmCrateDir.resolve("pkg/felrax_wasm_sdk_bg.wasm"),
    )
}

// yarn classic, matching the rest of the Wayren web tooling (icp-webcomponents pins
// yarn@1.22.22 with a v1 lockfile).
val yarnCommand =
    if (System.getProperty("os.name").lowercase().contains("windows")) "yarn.cmd" else "yarn"
val yarnLock = webProjectDir.resolve("yarn.lock")

// The canvas build needs vite from node_modules. Installing it is part of the build
// rather than a prerequisite the caller has to remember: a missing node_modules used
// to surface as "sh: 1: vite: not found" from inside a Gradle task. Once a lockfile
// exists the install is pinned to it, so a build can never silently drift.
val installWebCanvasDeps = tasks.register<Exec>("installWebCanvasDeps") {
    workingDir = webProjectDir
    val arguments = mutableListOf(yarnCommand, "install", "--non-interactive")
    if (yarnLock.isFile) arguments += "--frozen-lockfile"
    commandLine(arguments)
    inputs.files(webProjectDir.resolve("package.json"))
    inputs.files(project.fileTree(webProjectDir) { include("yarn.lock") })
    // yarn classic writes this on every install; using it instead of the whole
    // node_modules tree keeps Gradle from fingerprinting thousands of files.
    outputs.file(webProjectDir.resolve("node_modules/.yarn-integrity"))
}

val buildWebCanvas = tasks.register<Exec>("buildWebCanvas") {
    dependsOn(bindWasmCanvas, installWebCanvasDeps)
    workingDir = webProjectDir
    commandLine(yarnCommand, "run", "build:hosted")
    inputs.dir(webProjectDir.resolve("src"))
    inputs.dir(webProjectDir.resolve("public"))
    inputs.files(
        webProjectDir.resolve("index.html"), webProjectDir.resolve("package.json"),
        webProjectDir.resolve("vite.config.js"),
        wasmCrateDir.resolve("pkg/felrax_wasm_sdk.js"),
        wasmCrateDir.resolve("pkg/felrax_wasm_sdk_bg.wasm"),
    )
    outputs.dir(webProjectDir.resolve("dist"))
}

tasks.named("preBuild").configure { dependsOn(buildWebCanvas) }

tasks.configureEach {
    when (name) {
        // libfelrax_android.so used to be pulled in via :runtime; this module now
        // carries it directly, so it has to trigger the Rust build itself.
        "preDebugBuild" -> dependsOn(":app:buildRustDebug")
        "preReleaseBuild" -> dependsOn(":app:buildRustRelease")
        "compileDebugKotlin", "compileReleaseKotlin" -> dependsOn(syncSharedRuntimeSources)
        "compileDebugJavaWithJavac", "compileReleaseJavaWithJavac" ->
            dependsOn(syncSharedRuntimeSources)
    }
}

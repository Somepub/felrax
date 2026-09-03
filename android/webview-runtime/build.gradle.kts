import org.gradle.api.publish.maven.MavenPublication
import org.gradle.api.tasks.Exec

plugins {
    id("com.android.library")
    id("org.jetbrains.kotlin.android")
    id("maven-publish")
}

android {
    namespace = "ee.felrax.webview"
    compileSdk = 36

    defaultConfig { minSdk = 24 }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_11
        targetCompatibility = JavaVersion.VERSION_11
    }

    sourceSets.getByName("main") {
        assets.srcDir(rootProject.projectDir.resolve("../web/felrax-web/dist"))
    }

    kotlin.compilerOptions {
        jvmTarget.set(org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_11)
    }

    publishing { singleVariant("release") { withSourcesJar() } }
}

afterEvaluate {
    publishing {
        publications {
            create<MavenPublication>("release") {
                from(components["release"])
                groupId = "ee.felrax"
                artifactId = "felrax-android-sdk"
                version = project.version.toString()
            }
        }
        repositories {
            maven { name = "felrax"; url = uri(rootProject.layout.buildDirectory.dir("repository")) }
        }
    }
}

dependencies {
    api(project(":runtime"))
    api("androidx.core:core-ktx:1.13.1")
    api("androidx.webkit:webkit:1.13.0")
}

val repositoryDir = rootProject.projectDir.resolve("..")
val webProjectDir = repositoryDir.resolve("web/felrax-web")
val wasmCrateDir = repositoryDir.resolve("crates/felrax-wasm-sdk")
val wasmProfile = "wasm-release"
val wasmTarget = repositoryDir.resolve(
    "target/wasm32-unknown-unknown/${wasmProfile}/felrax_wasm_sdk.wasm"
)

val buildWasmCanvas = tasks.register<Exec>("buildWasmCanvas") {
    dependsOn(":runtime:prepareImeDex")
    workingDir = repositoryDir
    commandLine(
        "cargo", "build", "-p", "felrax-wasm-sdk",
        "--target", "wasm32-unknown-unknown", "--profile", wasmProfile,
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
    doFirst {
        wasmCrateDir.resolve("pkg").mkdirs()
    }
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

val yarnCommand =
    if (System.getProperty("os.name").lowercase().contains("windows")) {
        listOf("npx.cmd", "--yes", "yarn@1.22.22")
    } else {
        listOf("yarn")
    }
val installWebCanvasDeps = tasks.register<Exec>("installWebCanvasDeps") {
    workingDir = webProjectDir
    commandLine(yarnCommand + listOf("install", "--non-interactive", "--frozen-lockfile"))
    inputs.files(webProjectDir.resolve("package.json"))
    inputs.files(webProjectDir.resolve("yarn.lock"))
    outputs.file(webProjectDir.resolve("node_modules/.yarn-integrity"))
}

val buildWebCanvas = tasks.register<Exec>("buildWebCanvas") {
    dependsOn(bindWasmCanvas, installWebCanvasDeps)
    workingDir = webProjectDir
    commandLine(yarnCommand + listOf("run", "build:hosted"))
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
        "preDebugBuild" -> dependsOn(":runtime:buildRustDebug")
        "preReleaseBuild" -> dependsOn(":runtime:buildRustRelease")
    }
}

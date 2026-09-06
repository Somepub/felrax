import org.gradle.api.publish.maven.MavenPublication
import org.gradle.api.tasks.Exec
import java.nio.file.Files
import java.nio.file.StandardCopyOption
import java.util.jar.JarEntry
import java.util.jar.JarFile
import java.util.jar.JarOutputStream
import java.util.zip.ZipEntry
import java.util.zip.ZipFile
import java.util.zip.ZipOutputStream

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

fun mergeClassesJars(output: java.io.File, inputs: List<java.io.File>) {
    val temporary = Files.createTempFile(output.parentFile.toPath(), "felrax-classes", ".jar").toFile()
    val written = mutableSetOf<String>()
    JarOutputStream(temporary.outputStream().buffered()).use { destination ->
        for (input in inputs) {
            JarFile(input).use { source ->
                val entries = source.entries()
                while (entries.hasMoreElements()) {
                    val entry = entries.nextElement()
                    if (entry.isDirectory || !written.add(entry.name)) continue
                    destination.putNextEntry(JarEntry(entry.name))
                    source.getInputStream(entry).use { it.copyTo(destination) }
                    destination.closeEntry()
                }
            }
        }
    }
    Files.move(
        temporary.toPath(),
        output.toPath(),
        StandardCopyOption.REPLACE_EXISTING,
    )
}

fun mergeRuntimeIntoWebviewAar(variant: String) {
    val webviewAar = layout.buildDirectory.file("outputs/aar/webview-runtime-${variant.lowercase()}.aar").get().asFile
    val runtimeAar = rootProject.projectDir.resolve("runtime/build/outputs/aar/runtime-${variant.lowercase()}.aar")
    val sdkAar = rootProject.projectDir.resolve("sdk/build/outputs/aar/sdk-${variant.lowercase()}.aar")
    val imeGlueAar = rootProject.projectDir.resolve("ime-glue/build/outputs/aar/ime-glue-${variant.lowercase()}.aar")
    check(webviewAar.isFile) { "WebView AAR was not produced: $webviewAar" }
    check(runtimeAar.isFile) { "Runtime AAR was not produced: $runtimeAar" }
    check(sdkAar.isFile) { "SDK AAR was not produced: $sdkAar" }
    check(imeGlueAar.isFile) { "IME glue AAR was not produced: $imeGlueAar" }

    val classJars = listOf(webviewAar, runtimeAar, sdkAar, imeGlueAar).map { aar ->
        val jar = Files.createTempFile(webviewAar.parentFile.toPath(), "felrax-classes-input", ".jar").toFile()
        ZipFile(aar).use { archive ->
            val entry = archive.getEntry("classes.jar") ?: error("classes.jar missing from $aar")
            archive.getInputStream(entry).use { input ->
                jar.outputStream().use { output -> input.copyTo(output) }
            }
        }
        jar
    }
    val mergedClasses = Files.createTempFile(webviewAar.parentFile.toPath(), "felrax-classes", ".jar").toFile()
    mergeClassesJars(mergedClasses, classJars)

    val mergedAar = Files.createTempFile(webviewAar.parentFile.toPath(), "felrax-sdk", ".aar").toFile()
    val written = mutableSetOf<String>()
    ZipOutputStream(mergedAar.outputStream().buffered()).use { destination ->
        fun copyEntry(archive: ZipFile, name: String) {
            val entry = archive.getEntry(name) ?: return
            if (!written.add(name)) return
            destination.putNextEntry(ZipEntry(name))
            if (!entry.isDirectory) archive.getInputStream(entry).use { it.copyTo(destination) }
            destination.closeEntry()
        }

        fun copyAar(aar: java.io.File, include: (String) -> Boolean) {
            ZipFile(aar).use { archive ->
                val entries = archive.entries()
                while (entries.hasMoreElements()) {
                    val entry = entries.nextElement()
                    if (include(entry.name)) copyEntry(archive, entry.name)
                }
            }
        }

        copyAar(webviewAar) { name ->
            name != "classes.jar" && name != "AndroidManifest.xml" && name != "R.txt"
        }
        copyAar(runtimeAar) { name ->
            name != "classes.jar" && !name.startsWith("META-INF/")
        }
        copyAar(sdkAar) { name ->
            name != "classes.jar" && !name.startsWith("META-INF/")
        }
        copyAar(imeGlueAar) { name ->
            name != "classes.jar" && !name.startsWith("META-INF/")
        }
        destination.putNextEntry(ZipEntry("classes.jar"))
        mergedClasses.inputStream().use { it.copyTo(destination) }
        destination.closeEntry()
    }
    Files.move(
        mergedAar.toPath(),
        webviewAar.toPath(),
        StandardCopyOption.REPLACE_EXISTING,
    )
    classJars.forEach { it.delete() }
    mergedClasses.delete()
}

fun configureFatAar(variant: String) {
    tasks.configureEach {
        if (name == "bundle${variant}Aar") {
            inputs.files(
                rootProject.projectDir.resolve("runtime/build/outputs/aar/runtime-${variant.lowercase()}.aar"),
                rootProject.projectDir.resolve("sdk/build/outputs/aar/sdk-${variant.lowercase()}.aar"),
                rootProject.projectDir.resolve("ime-glue/build/outputs/aar/ime-glue-${variant.lowercase()}.aar"),
            )
            dependsOn(":runtime:bundle${variant}Aar", ":sdk:bundle${variant}Aar", ":ime-glue:bundle${variant}Aar")
            doLast { mergeRuntimeIntoWebviewAar(variant) }
        }
    }
}

configureFatAar("Debug")
configureFatAar("Release")

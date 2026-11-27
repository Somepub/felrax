import org.jetbrains.kotlin.gradle.dsl.JvmTarget
import org.gradle.internal.os.OperatingSystem
import org.gradle.api.tasks.Exec
import org.gradle.api.publish.maven.MavenPublication
import java.util.Properties

plugins {
    id("com.android.library")
    id("maven-publish")
}

android {
    namespace = "ee.felrax.runtime"
    compileSdk = 37

    defaultConfig {
        minSdk = 24
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    kotlin.compilerOptions {
        jvmTarget.set(JvmTarget.JVM_17)
    }
    publishing { singleVariant("release") }
}

afterEvaluate {
    publishing {
        publications {
            create<MavenPublication>("release") {
                from(components["release"])
                groupId = project.group.toString()
                artifactId = "felrax-android-runtime"
                version = project.version.toString()
            }
        }
        repositories {
            maven { name = "felrax"; url = uri(rootProject.layout.buildDirectory.dir("repository")) }
        }
    }
}

val repositoryRoot = rootProject.projectDir.parentFile
val rustProjectDir = rootProject.file("rust")
val felraxAndroidAbi = System.getenv("FELRAX_ANDROID_ABI") ?: "arm64-v8a"
val felraxRustTarget = when (felraxAndroidAbi) {
    "x86_64" -> "x86_64-linux-android"
    "x86" -> "i686-linux-android"
    else -> "aarch64-linux-android"
}

val felraxRustTargetDir = repositoryRoot.resolve("target/$felraxRustTarget")

fun findNdkDir(): File? {
    System.getenv("ANDROID_NDK_HOME")?.let { return file(it).takeIf { value -> value.isDirectory } }
    System.getenv("ANDROID_NDK_ROOT")?.let { return file(it).takeIf { value -> value.isDirectory } }
    val localProps = Properties()
    val localPropsFile = rootProject.file("local.properties")
    if (localPropsFile.exists()) localProps.load(localPropsFile.inputStream())
    val sdkDir = localProps.getProperty("sdk.dir")
        ?.let(::file)
        ?.takeIf(File::isDirectory)
        ?: return null
    val managed = file("$sdkDir/ndk/30.0.14904198")
    if (managed.isDirectory) return managed
    val bundle = file("$sdkDir/ndk-bundle")
    return bundle.takeIf(File::isDirectory)
}

val ndkHostTag = when {
    OperatingSystem.current().isWindows -> "windows-x86_64"
    else -> "linux-x86_64"
}

fun Exec.useAndroidNdkToolchain() {
    val ndkDir = findNdkDir()
        ?: throw GradleException("Android NDK was not found: set ANDROID_NDK_HOME or sdk.dir in local.properties")
    val bin = ndkDir.resolve("toolchains/llvm/prebuilt/$ndkHostTag/bin")
    val sdkDir = ndkDir.parentFile.parentFile
    val ninjaName = if (OperatingSystem.current().isWindows) "ninja.exe" else "ninja"
    val sdkNinja = sdkDir.resolve("cmake").listFiles()
        ?.sortedByDescending(File::getName)
        ?.map { it.resolve("bin/$ninjaName") }
        ?.firstOrNull(File::isFile)
    val scriptSuffix = if (OperatingSystem.current().isWindows) ".cmd" else ""
    val clang = bin.resolve("${felraxRustTarget}24-clang$scriptSuffix")
    val clangxx = bin.resolve("${felraxRustTarget}24-clang++$scriptSuffix")
    check(clang.isFile) { "NDK clang was not found: $clang" }
    val tripleEnv = felraxRustTarget.uppercase().replace('-', '_')
    environment("ANDROID_NDK_HOME", ndkDir.absolutePath)
    environment(
        "CMAKE_TOOLCHAIN_FILE",
        ndkDir.resolve("build/cmake/android.toolchain.cmake").absolutePath,
    )
    environment("CMAKE_MAKE_PROGRAM", System.getenv("CMAKE_MAKE_PROGRAM") ?: sdkNinja?.absolutePath ?: ninjaName)
    environment("RUST_FONTCONFIG_DLOPEN", "1")
    environment("CARGO_TARGET_${tripleEnv}_LINKER", clang.absolutePath)
    environment("CC_$felraxRustTarget", clang.absolutePath)
    environment("CXX_$felraxRustTarget", clangxx.absolutePath)
    environment("AR_$felraxRustTarget", bin.resolve("llvm-ar").absolutePath)
    environment("RANLIB_$felraxRustTarget", bin.resolve("llvm-ranlib").absolutePath)
}

fun registerRustTask(
    variant: String,
    profile: String,
    release: Boolean,
) = tasks.register<Exec>("buildRust${variant.replaceFirstChar(Char::uppercaseChar)}") {
    workingDir = rustProjectDir
    useAndroidNdkToolchain()
    val args = mutableListOf(
        "cargo", "build", "--target", felraxRustTarget, "-p", "felrax-android",
    )
    if (release) args += "--release" else args += listOf("--profile", profile)
    val rustFeatures = System.getenv("FELRAX_RUST_FEATURES")
        ?.split(',')
        ?.map(String::trim)
        ?.filter(String::isNotEmpty)
        ?.toMutableList()
        ?: mutableListOf()
    if (System.getenv("FELRAX_STRESS_VISUAL") == "1") {
        rustFeatures += "stress-visual"
        environment("FELRAX_STRESS_VISUAL_MODE", System.getenv("FELRAX_STRESS_VISUAL_MODE") ?: "stream-burst")
        environment("FELRAX_STRESS_VISUAL_OBJECTS", System.getenv("FELRAX_STRESS_VISUAL_OBJECTS") ?: "1000")
        environment("FELRAX_STRESS_VISUAL_SEED", System.getenv("FELRAX_STRESS_VISUAL_SEED") ?: "24301")
    }
    if (rustFeatures.isNotEmpty()) args += listOf("--features", rustFeatures.distinct().joinToString(","))
    commandLine(args)
    inputs.files(repositoryRoot.resolve("Cargo.toml"), repositoryRoot.resolve("Cargo.lock"))
    inputs.property("stressVisual", System.getenv("FELRAX_STRESS_VISUAL") ?: "0")
    inputs.property("rustFeatures", System.getenv("FELRAX_RUST_FEATURES") ?: "")
    inputs.property("androidAbi", felraxAndroidAbi)
    inputs.property("stressVisualMode", System.getenv("FELRAX_STRESS_VISUAL_MODE") ?: "stream-burst")
    inputs.property("stressVisualObjects", System.getenv("FELRAX_STRESS_VISUAL_OBJECTS") ?: "1000")
    inputs.property("stressVisualSeed", System.getenv("FELRAX_STRESS_VISUAL_SEED") ?: "24301")
    inputs.dir(repositoryRoot.resolve("android/rust/src"))
    inputs.files(fileTree(repositoryRoot.resolve("crates")) { exclude("felrax-wasm-sdk/pkg/**") })
    inputs.dir(repositoryRoot.resolve("galileo"))
    outputs.file(felraxRustTargetDir.resolve("$profile/libfelrax_android.so"))
    doLast {
        val source = felraxRustTargetDir.resolve("$profile/libfelrax_android.so")
        check(source.isFile) { "Rust build did not produce $source" }
        val destinationDir = file("src/main/jniLibs/$felraxAndroidAbi").apply { mkdirs() }
        source.copyTo(destinationDir.resolve("libfelrax_android.so"), overwrite = true)
        val ndkDir = findNdkDir() ?: throw GradleException("Android NDK was not found")
        val cxx = ndkDir.resolve(
            "toolchains/llvm/prebuilt/$ndkHostTag/sysroot/usr/lib/$felraxRustTarget/libc++_shared.so",
        )
        check(cxx.isFile) { "NDK C++ runtime was not found: $cxx" }
        cxx.copyTo(destinationDir.resolve("libc++_shared.so"), overwrite = true)
    }
}

val buildRustDebug = registerRustTask("debug", "android-dev", false)
val buildRustRelease = registerRustTask("release", "release", true)

fun registerNetworkEngineBuild(variant: String, release: Boolean) =
    tasks.register<Exec>("buildEmbeddedNetworkEngine${variant.replaceFirstChar(Char::uppercaseChar)}") {
        workingDir = repositoryRoot
        useAndroidNdkToolchain()
        val arguments = mutableListOf(
            "cargo", "build", "--target", felraxRustTarget,
            "-p", "felrax-android-network-engine",
        )
        if (release) arguments += "--release"
        commandLine(arguments)
        inputs.files(repositoryRoot.resolve("Cargo.toml"), repositoryRoot.resolve("Cargo.lock"))
        inputs.property("androidAbi", felraxAndroidAbi)
        inputs.dir(repositoryRoot.resolve("proto"))
        inputs.dir(repositoryRoot.resolve("crates/felrax-network-engine"))
        inputs.dir(repositoryRoot.resolve("crates/felrax-network-plugin"))
        inputs.dir(repositoryRoot.resolve("samples/felrax-android-network-plugin/rust"))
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
        "preDebugBuild" -> dependsOn(buildRustDebug, buildEmbeddedNetworkEngineDebug)
        "preReleaseBuild" -> dependsOn(buildRustRelease, buildEmbeddedNetworkEngineRelease)
    }
}

dependencies {
    api(project(":sdk"))
    api(project(":ime-glue"))
    implementation(libs.androidx.core.ktx)
    implementation(libs.protobuf.javalite)
    testImplementation("junit:junit:4.13.2")
}

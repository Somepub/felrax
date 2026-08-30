import org.jetbrains.kotlin.gradle.dsl.JvmTarget
import org.gradle.internal.os.OperatingSystem
import org.gradle.api.tasks.Exec
import org.gradle.api.tasks.TaskProvider
import java.util.Properties

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
}

val felraxNdkVersion = "30.0.14904198"

android {
    namespace = "ee.felrax.android"
    compileSdk = 36
    ndkVersion = felraxNdkVersion

    buildFeatures {
        aidl = true
    }

    sourceSets {
        getByName("main") {
            aidl.srcDir("src/main/aidl")
            jniLibs.srcDir("src/main/jniLibs")
        }
    }

    defaultConfig {
        applicationId = "ee.felrax.android"
        minSdk = 26
        targetSdk = 34
        versionCode = 1
        versionName = "1.0"

        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
        vectorDrawables { useSupportLibrary = true }
    }

    buildTypes {
        release {
            isMinifyEnabled = false
            proguardFiles(
                    getDefaultProguardFile("proguard-android-optimize.txt"),
                    "proguard-rules.pro"
            )
        }
    }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_11
        targetCompatibility = JavaVersion.VERSION_11
    }

    kotlin {
        compilerOptions {
            jvmTarget.set(JvmTarget.JVM_11)
        }
    }

    packaging { resources { excludes += "/META-INF/{AL2.0,LGPL2.1}" } }
}

fun findNdkDir(): File? {
    System.getenv("ANDROID_NDK_HOME")?.let { return file(it).takeIf { f -> f.isDirectory } }
    System.getenv("ANDROID_NDK_ROOT")?.let { return file(it).takeIf { f -> f.isDirectory } }

    val localProps = Properties()
    val localPropsFile = rootProject.file("local.properties")
    if (localPropsFile.exists()) localProps.load(localPropsFile.inputStream())

    val sdkDir = localProps.getProperty("sdk.dir")
        ?.let { file(it) }
        ?.takeIf { it.isDirectory }
        ?: return null

    val managed = file("$sdkDir/ndk/$felraxNdkVersion")
    if (managed.isDirectory) return managed

    val bundle = file("$sdkDir/ndk-bundle")
    if (bundle.isDirectory) return bundle

    return null
}

val repositoryRoot = rootProject.projectDir.parentFile
val rustProjectDir = rootProject.file("rust")
val embeddedImeDex = repositoryRoot.resolve("crates/felrax-core/src/platform/ime/classes.dex")
val felraxAndroidAbi = System.getenv("FELRAX_ANDROID_ABI") ?: "arm64-v8a"
val felraxRustTarget = when (felraxAndroidAbi) {
    "x86_64" -> "x86_64-linux-android"
    "x86" -> "i686-linux-android"
    else -> "aarch64-linux-android"
}
val felraxRustTargetDir = repositoryRoot.resolve("target/$felraxRustTarget")

fun registerImeDexTask(variant: String) =
    tasks.register<Copy>("prepareImeDex${variant.replaceFirstChar(Char::uppercaseChar)}") {
        val sourceVariant = variant.replaceFirstChar(Char::uppercaseChar)
        dependsOn(":ime-glue:buildClassesDex$sourceVariant")
        from(rootProject.file("ime-glue/build/outputs/dex/$variant/classes.dex"))
        into(embeddedImeDex.parentFile)
    }

fun registerRustTask(
    variant: String,
    profile: String,
    release: Boolean,
    imeDexTask: TaskProvider<Copy>,
) =
    tasks.register<Exec>("buildRust${variant.replaceFirstChar(Char::uppercaseChar)}") {
        dependsOn(imeDexTask)

        workingDir = rustProjectDir
        val args = mutableListOf(
            "cargo",
            "ndk",
            "-t",
            felraxAndroidAbi,
            "build",
            "-p",
            "felrax-android",
        )
        if (release) {
            args += "--release"
        } else {
            args += listOf("--profile", profile)
        }
        if (System.getenv("FELRAX_STRESS_VISUAL") == "1") {
            args += listOf("--features", "stress-visual")
            environment("FELRAX_STRESS_VISUAL_MODE", System.getenv("FELRAX_STRESS_VISUAL_MODE") ?: "stream-burst")
            environment("FELRAX_STRESS_VISUAL_OBJECTS", System.getenv("FELRAX_STRESS_VISUAL_OBJECTS") ?: "1000")
            environment("FELRAX_STRESS_VISUAL_SEED", System.getenv("FELRAX_STRESS_VISUAL_SEED") ?: "24301")
        }
        commandLine(args)

        inputs.files(
            repositoryRoot.resolve("Cargo.toml"),
            repositoryRoot.resolve("Cargo.lock"),
            embeddedImeDex,
        )
        inputs.property("stressVisual", System.getenv("FELRAX_STRESS_VISUAL") ?: "0")
        inputs.property("androidAbi", felraxAndroidAbi)
        inputs.property("stressVisualMode", System.getenv("FELRAX_STRESS_VISUAL_MODE") ?: "stream-burst")
        inputs.property("stressVisualObjects", System.getenv("FELRAX_STRESS_VISUAL_OBJECTS") ?: "1000")
        inputs.property("stressVisualSeed", System.getenv("FELRAX_STRESS_VISUAL_SEED") ?: "24301")
        inputs.dir(repositoryRoot.resolve("android/rust/src"))
        inputs.files(
            fileTree(repositoryRoot.resolve("crates")) {
                exclude("felrax-wasm-sdk/pkg/**")
            }
        )
        inputs.dir(repositoryRoot.resolve("galileo"))
        outputs.file(
            felraxRustTargetDir.resolve("$profile/libfelrax_android.so")
        )

        doLast {
            val source = felraxRustTargetDir.resolve("$profile/libfelrax_android.so")
            check(source.isFile) { "Rust build did not produce $source" }

            val destinationDir = file("src/main/jniLibs/$felraxAndroidAbi")
            destinationDir.mkdirs()
            source.copyTo(
                destinationDir.resolve("libfelrax_android.so"),
                overwrite = true,
            )

            val allowedNativeLibraries = setOf("libfelrax_android.so", "libc++_shared.so")
            val jniRoot = file("src/main/jniLibs")
            if (jniRoot.isDirectory) {
                jniRoot.walkTopDown()
                    .filter {
                        it.isFile &&
                            it.extension == "so" &&
                            it.name !in allowedNativeLibraries
                    }
                    .forEach {
                        check(it.delete()) { "Unable to remove unexpected JNI artifact: $it" }
                    }
            }

            val ndkDir = findNdkDir()
                ?: throw GradleException(
                    "NDK $felraxNdkVersion was not found. Install it through Android Studio's SDK Manager."
                )
            val hostTag = when {
                OperatingSystem.current().isWindows -> "windows-x86_64"
                OperatingSystem.current().isMacOsX -> "darwin-x86_64"
                else -> "linux-x86_64"
            }
            val runtime = ndkDir.resolve(
                "toolchains/llvm/prebuilt/$hostTag/sysroot/usr/lib/" +
                    "$felraxRustTarget/libc++_shared.so"
            )
            check(runtime.isFile) { "NDK runtime was not found: $runtime" }
            runtime.copyTo(
                destinationDir.resolve("libc++_shared.so"),
                overwrite = true,
            )
        }
    }

val prepareImeDexDebug = registerImeDexTask("debug")
val prepareImeDexRelease = registerImeDexTask("release")
val buildRustDebug = registerRustTask("debug", "android-dev", false, prepareImeDexDebug)
val buildRustRelease = registerRustTask("release", "release", true, prepareImeDexRelease)

tasks.configureEach {
    when (name) {
        "preDebugBuild" -> dependsOn(buildRustDebug)
        "preReleaseBuild" -> dependsOn(buildRustRelease)
    }
}

dependencies {
    implementation("androidx.core:core-ktx:1.10.1")
    implementation("androidx.annotation:annotation:1.9.1")
    implementation("androidx.lifecycle:lifecycle-runtime-ktx:2.4.1")
    implementation("androidx.documentfile:documentfile:1.0.1")
    implementation("io.grpc:grpc-okhttp:1.78.0")
    implementation("io.grpc:grpc-protobuf-lite:1.78.0")
    implementation("io.grpc:grpc-stub:1.78.0")
    implementation("com.google.protobuf:protobuf-javalite:4.33.4")
    implementation("com.google.android.gms:play-services-code-scanner:16.1.0")

    testImplementation("junit:junit:4.13.2")
    androidTestImplementation("androidx.test.ext:junit:1.3.0")
    androidTestImplementation("androidx.test.espresso:espresso-core:3.7.0")
}

import org.jetbrains.kotlin.gradle.dsl.JvmTarget
import org.gradle.internal.os.OperatingSystem
import java.util.Properties


plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
}

android {
    namespace = "ee.felrax.android"
    compileSdk = 36
    ndkVersion = "26.1.10909125"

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

// ---------------------------------------------------------------------------
// Copy libc++_shared.so from the NDK into jniLibs so that openh264 (a C++
// library pulled in by the Rust openh264 crate) can load at runtime.
// Without this the app crashes with "library libc++_shared.so not found".
//
// We locate the NDK ourselves (from local.properties + ndkVersion) to avoid
// calling android.ndkDirectory, which throws during configuration phase when
// the NDK has not been installed through the SDK Manager.
// ---------------------------------------------------------------------------
fun findNdkDir(): File? {
    // 1. Explicit env var (CI / custom installs)
    System.getenv("ANDROID_NDK_HOME")?.let { return file(it).takeIf { f -> f.isDirectory } }
    System.getenv("ANDROID_NDK_ROOT")?.let { return file(it).takeIf { f -> f.isDirectory } }

    // 2. Read sdk.dir from local.properties
    val localProps = Properties()
    val localPropsFile = rootProject.file("local.properties")
    if (localPropsFile.exists()) localProps.load(localPropsFile.inputStream())

    val sdkDir = localProps.getProperty("sdk.dir")
        ?.let { file(it) }
        ?.takeIf { it.isDirectory }
        ?: return null

    val ndkVer = "26.1.10909125"   // must match ndkVersion above

    // 3. SDK-managed NDK: <sdk>/ndk/<version>
    val managed = file("$sdkDir/ndk/$ndkVer")
    if (managed.isDirectory) return managed

    // 4. Legacy ndk-bundle location
    val bundle = file("$sdkDir/ndk-bundle")
    if (bundle.isDirectory) return bundle

    return null
}

tasks.named("preBuild") {
    doFirst {
        val ndkDir = findNdkDir()
        if (ndkDir == null) {
            println("WARNING: Could not locate NDK — skipping libc++_shared.so copy.")
            println("         Install NDK 26.1.10909125 via SDK Manager, or set ANDROID_NDK_HOME.")
            return@doFirst
        }

        val hostTag = when {
            OperatingSystem.current().isWindows -> "windows-x86_64"
            OperatingSystem.current().isMacOsX  -> "darwin-x86_64"
            else                                -> "linux-x86_64"
        }

        // ABIs we package — extend if you add x86_64 emulator support.
        val abis = mapOf(
            "arm64-v8a"   to "aarch64-linux-android",
            "armeabi-v7a" to "arm-linux-androideabi",
            "x86_64"      to "x86_64-linux-android",
        )

        abis.forEach { (abi, triple) ->
            val src = file(
                "$ndkDir/toolchains/llvm/prebuilt/$hostTag/sysroot/usr/lib/$triple/libc++_shared.so"
            )
            if (src.exists()) {
                val destDir = file("src/main/jniLibs/$abi")
                destDir.mkdirs()
                src.copyTo(file("$destDir/libc++_shared.so"), overwrite = true)
                println("Copied libc++_shared.so -> jniLibs/$abi/")
            } else {
                println("WARNING: libc++_shared.so not found at $src — skipping $abi")
            }
        }
    }
}

dependencies {
    implementation("androidx.core:core-ktx:1.10.1")
    implementation("androidx.annotation:annotation:1.9.1")
    implementation("androidx.lifecycle:lifecycle-runtime-ktx:2.4.1")

    // Direct gRPC for camera streaming — bypasses Binder IPC entirely
    implementation("io.grpc:grpc-okhttp:1.78.0")
    implementation("io.grpc:grpc-protobuf-lite:1.78.0")
    implementation("io.grpc:grpc-stub:1.78.0")
    implementation("com.google.protobuf:protobuf-javalite:4.33.4")

    // WebRTC for H.264 camera streaming to MediaMTX via WHIP
    // io.github.webrtc-sdk uses the same org.webrtc.* package namespace as the
    // old google-webrtc artifact but is actively maintained and on Maven Central.
    implementation("io.getstream:stream-webrtc-android:1.3.8")

    // FFmpeg for hardware-accelerated video stream decoding (LGPL, commercial-safe)
    // Downloaded automatically by the downloadFfmpeg task — see below

    testImplementation("junit:junit:4.13.2")
    androidTestImplementation("androidx.test.ext:junit:1.3.0")
    androidTestImplementation("androidx.test.espresso:espresso-core:3.7.0")
}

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
    ndkVersion = "30.0.14904198"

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
    System.getenv("ANDROID_NDK_HOME")?.let { return file(it).takeIf { f -> f.isDirectory } }
    System.getenv("ANDROID_NDK_ROOT")?.let { return file(it).takeIf { f -> f.isDirectory } }

    val localProps = Properties()
    val localPropsFile = rootProject.file("local.properties")
    if (localPropsFile.exists()) localProps.load(localPropsFile.inputStream())

    val sdkDir = localProps.getProperty("sdk.dir")
        ?.let { file(it) }
        ?.takeIf { it.isDirectory }
        ?: return null

    val ndkVer = "30.0.14904198"

    val managed = file("$sdkDir/ndk/$ndkVer")
    if (managed.isDirectory) return managed

    val bundle = file("$sdkDir/ndk-bundle")
    if (bundle.isDirectory) return bundle

    return null
}

tasks.named("preBuild") {
    doFirst {
        val allowedNativeLibraries = setOf("libfelrax_android.so", "libc++_shared.so")
        val jniRoot = file("src/main/jniLibs")
        if (jniRoot.isDirectory) {
            jniRoot.walkTopDown()
                .filter { it.isFile && it.extension == "so" && it.name !in allowedNativeLibraries }
                .forEach {
                    println("Removing unexpected JNI artifact: ${it.relativeTo(jniRoot)}")
                    check(it.delete()) { "Unable to remove unexpected JNI artifact: $it" }
                }
        }

        val ndkDir = findNdkDir()
        if (ndkDir == null) {
            println("WARNING: Could not locate NDK — skipping libc++_shared.so copy.")
            println("         Install NDK 30.0.14904198 via SDK Manager, or set ANDROID_NDK_HOME.")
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
            if (!file("src/main/jniLibs/$abi/libfelrax_android.so").isFile) {
                return@forEach
            }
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

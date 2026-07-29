import org.gradle.api.tasks.Exec
import org.gradle.api.tasks.TaskProvider

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
}

android {
    namespace = "com.felrax.networkplugin"
    compileSdk = 34

    defaultConfig {
        applicationId = "com.felrax.networkplugin"
        minSdk = 26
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
    implementation(files("libs/felrax-sdk.aar"))

    implementation("io.grpc:grpc-okhttp:1.78.0")
    implementation("io.grpc:grpc-protobuf-lite:1.78.0")
    implementation("io.grpc:grpc-stub:1.78.0")
    implementation("com.google.protobuf:protobuf-javalite:4.33.4")
}

val felraxAndroidRoot = rootProject.rootDir.resolve("../..").canonicalFile
val felraxGradle = felraxAndroidRoot.resolve(
    if (org.gradle.internal.os.OperatingSystem.current().isWindows) {
        "gradlew.bat"
    } else {
        "gradlew"
    }
)

fun registerSdkPreparation(variant: String): TaskProvider<Copy> {
    val taskVariant = variant.replaceFirstChar(Char::uppercaseChar)
    val buildSdk = tasks.register<Exec>("buildFelraxSdk$taskVariant") {
        workingDir = felraxAndroidRoot
        commandLine(felraxGradle.absolutePath, ":sdk:assemble$taskVariant")
    }

    return tasks.register<Copy>("prepareFelraxSdk$taskVariant") {
        dependsOn(buildSdk)
        from(felraxAndroidRoot.resolve("sdk/build/outputs/aar/sdk-$variant.aar"))
        into(layout.projectDirectory.dir("libs"))
        rename { "felrax-sdk.aar" }
    }
}

val prepareFelraxSdkDebug = registerSdkPreparation("debug")
val prepareFelraxSdkRelease = registerSdkPreparation("release")

tasks.configureEach {
    when (name) {
        "preDebugBuild" -> dependsOn(prepareFelraxSdkDebug)
        "preReleaseBuild" -> dependsOn(prepareFelraxSdkRelease)
    }
}

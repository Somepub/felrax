import com.android.build.gradle.BaseExtension
import org.gradle.kotlin.dsl.support.serviceOf
import java.util.zip.ZipFile
import org.gradle.process.ExecOperations

plugins {
    id("com.android.library")
    id("org.jetbrains.kotlin.android")
}

android {
    namespace = "ee.felrax.rust.ime.glue"

    compileSdk = 36

    defaultConfig {
        minSdk = 24
        consumerProguardFiles("consumer-rules.pro")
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
}

kotlin {
    compilerOptions {
        jvmTarget.set(org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_11)
    }
}

dependencies {
    implementation("androidx.core:core-ktx:1.13.1")
    implementation("androidx.appcompat:appcompat:1.7.0")
    implementation("com.google.android.material:material:1.12.0")
}

fun registerDexTask(variant: String) {
    val taskVariant = variant.replaceFirstChar(Char::uppercaseChar)
    tasks.register("buildClassesDex$taskVariant") {
        dependsOn("assemble$taskVariant")

        group = "custom"
        description = "Builds the $variant IME classes as an embedded Dex file"

        val inputAarPath =
            layout.buildDirectory.file("outputs/aar/${project.name}-$variant.aar").get().asFile
        val outputDir = layout.buildDirectory.dir("outputs/dex/$variant").get().asFile
        val classesJar = File(outputDir, "classes.jar")
        val classesDex = File(outputDir, "classes.dex")

        inputs.file(inputAarPath)
        outputs.file(classesDex)

        doLast {
            outputDir.mkdirs()

            ZipFile(inputAarPath).use { zip ->
                val entry =
                    zip.getEntry("classes.jar") ?: throw GradleException("No classes.jar in AAR")
                zip.getInputStream(entry).use { input ->
                    classesJar.outputStream().use(input::copyTo)
                }
            }

            val baseExtension = project.extensions.getByType<BaseExtension>()
            val sdkDir = baseExtension.sdkDirectory
            val androidJar =
                File(sdkDir, "platforms/${baseExtension.compileSdkVersion}/android.jar")
            val buildToolsDir = File(sdkDir, "build-tools")
                .listFiles()
                .orEmpty()
                .sortedArray()
                .lastOrNull()
                ?: throw GradleException("Build tools not found")
            val d8Exe =
                if (org.gradle.internal.os.OperatingSystem.current().isWindows) "d8.bat" else "d8"

            project.serviceOf<ExecOperations>().exec {
                commandLine(
                    File(buildToolsDir, d8Exe).absolutePath,
                    "--output",
                    outputDir.absolutePath,
                    "--lib",
                    androidJar.absolutePath,
                    classesJar.absolutePath,
                )
            }
        }
    }
}

registerDexTask("debug")
registerDexTask("release")

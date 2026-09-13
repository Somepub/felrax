import java.nio.file.Files
import java.nio.file.StandardCopyOption
import java.util.jar.JarEntry
import java.util.jar.JarFile
import java.util.jar.JarOutputStream
import org.objectweb.asm.ClassReader
import org.objectweb.asm.ClassVisitor
import org.objectweb.asm.ClassWriter
import org.objectweb.asm.MethodVisitor
import org.objectweb.asm.Opcodes

buildscript {
    repositories {
        google()
        mavenCentral()
    }
    dependencies {
        classpath("org.ow2.asm:asm:9.9")
    }
}

plugins {
    id("com.android.library") version "8.13.0" apply false
    id("com.android.application") version "8.13.0" apply false
    id("org.jetbrains.kotlin.android") version "2.3.0" apply false
    id("com.google.protobuf") version "0.9.5" apply false
}

fun stripMethodParameters(file: java.io.File) {
    val temporary = file.resolveSibling("${file.name}.tmp")
    JarFile(file).use { input ->
        JarOutputStream(Files.newOutputStream(temporary.toPath())).use { output ->
            input.stream().forEach { entry ->
                output.putNextEntry(JarEntry(entry.name))
                var bytes = input.getInputStream(entry).use { it.readBytes() }
                if (entry.name.endsWith(".class")) {
                    val reader = ClassReader(bytes)
                    val writer = ClassWriter(0)
                    reader.accept(object : ClassVisitor(Opcodes.ASM9, writer) {
                        override fun visitMethod(
                            access: Int,
                            name: String,
                            descriptor: String,
                            signature: String?,
                            exceptions: Array<out String>?
                        ): MethodVisitor {
                            val delegate = super.visitMethod(access, name, descriptor, signature, exceptions)
                            return object : MethodVisitor(Opcodes.ASM9, delegate) {
                                override fun visitParameter(name: String?, access: Int) {
                                }
                            }
                        }
                    }, 0)
                    bytes = writer.toByteArray()
                }
                output.write(bytes)
                output.closeEntry()
            }
        }
    }
    Files.move(
        temporary.toPath(),
        file.toPath(),
        StandardCopyOption.REPLACE_EXISTING,
        StandardCopyOption.ATOMIC_MOVE,
    )
}

subprojects {
    if (name == "sdk" || name == "ime-glue") {
        tasks.matching { it.name == "syncReleaseLibJars" }.configureEach {
            doLast {
                val classesJar = project.layout.buildDirectory
                    .file("intermediates/aar_main_jar/release/syncReleaseLibJars/classes.jar")
                    .get()
                    .asFile
                if (classesJar.isFile) {
                    stripMethodParameters(classesJar)
                }
            }
        }
    }
}

allprojects {
    group = "ee.felrax"
    version = providers.environmentVariable("FELRAX_VERSION").orElse("0.1.0-beta1").get()
}

tasks.register("publishAndroidPluginSdk") {
    group = "felrax sdk"
    description = "Publish the plugin-only Felrax Android SDK to the local Maven repository"
    dependsOn(":sdk:publishReleasePublicationToFelraxRepository")
}

tasks.register("publishAndroidFullSdk") {
    group = "felrax sdk"
    description = "Publish the Felrax runtime and native UI SDK to the local Maven repository"
    dependsOn(
        ":sdk:publishReleasePublicationToFelraxRepository",
        ":ime-glue:publishReleasePublicationToFelraxRepository",
        ":camera:publishReleasePublicationToFelraxRepository",
        ":runtime:publishReleasePublicationToFelraxRepository",
        ":native-host:publishReleasePublicationToFelraxRepository",
        ":felrax-android:publishReleasePublicationToFelraxRepository",
    )
}

tasks.register("publishAndroidWebViewSdk") {
    group = "felrax sdk"
    description = "Publish the optional Felrax Android WebView SDK to the local Maven repository"
    dependsOn(
        ":sdk:publishReleasePublicationToFelraxRepository",
        ":ime-glue:publishReleasePublicationToFelraxRepository",
        ":runtime:publishReleasePublicationToFelraxRepository",
        ":webview-runtime:publishReleasePublicationToFelraxRepository",
    )
}

tasks.register("publishAndroidSdk") {
    group = "felrax sdk"
    description = "Publish the default full native Felrax Android SDK"
    dependsOn("publishAndroidFullSdk")
}

tasks.register("publishAllAndroidSdks") {
    group = "felrax sdk"
    description = "Publish plugin, full native and optional WebView Android SDKs"
    dependsOn("publishAndroidFullSdk", "publishAndroidWebViewSdk")
}

tasks.register("installAndroidNativeDemo") {
    group = "felrax demos"
    description = "Build and install the native egui/Galileo Felrax demo"
    dependsOn(":app:installDebug")
}

tasks.register("installAndroidWebViewDemo") {
    group = "felrax demos"
    description = "Build and install the WebView Felrax demo from the locally published SDK"
    dependsOn(":webview:installDebug")
}

tasks.register("installAndroidNativeWebViewDemo") {
    group = "felrax demos"
    description = "Build and install the native/WebView demo from the locally published SDK"
    dependsOn(":native-webview:installDebug")
}

tasks.register("assembleAndroidDemos") {
    group = "felrax demos"
    description = "Assemble all Felrax Android applications"
    dependsOn(":app:assembleDebug", ":webview:assembleDebug", ":native-webview:assembleDebug")
}

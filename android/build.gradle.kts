import java.nio.file.Files
import java.nio.file.StandardCopyOption
import java.util.jar.JarEntry
import java.util.jar.JarFile
import java.util.jar.JarOutputStream
import org.gradle.api.publish.PublishingExtension
import org.gradle.api.publish.maven.MavenPublication
import org.gradle.api.tasks.bundling.Jar
import org.objectweb.asm.ClassReader
import org.objectweb.asm.ClassVisitor
import org.objectweb.asm.ClassWriter
import org.objectweb.asm.MethodVisitor
import org.objectweb.asm.Opcodes

val felraxNexusUrl = providers.gradleProperty("felraxNexusUrl")
    .orElse(providers.environmentVariable("FELRAX_NEXUS_URL"))
    .orElse("https://nexus.wayren.ee/repository/felrax/")
val felraxNexusUsername = providers.gradleProperty("felraxNexusUsername")
    .orElse(providers.environmentVariable("FELRAX_NEXUS_USERNAME"))
val felraxNexusPassword = providers.gradleProperty("felraxNexusPassword")
    .orElse(providers.environmentVariable("FELRAX_NEXUS_PASSWORD"))

buildscript {
    repositories {
        google()
        mavenCentral()
    }
    dependencies {
        classpath("org.ow2.asm:asm:9.10.1")
    }
}

plugins {
    id("com.android.library") version "9.2.1" apply false
    id("com.android.application") version "9.2.1" apply false
    id("com.google.protobuf") version "0.10.0" apply false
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

    plugins.withId("maven-publish") {
        val artifactTitle = when (name) {
            "sdk" -> "Felrax Android Plugin API"
            "ime-glue" -> "Felrax Android IME Glue"
            "camera" -> "Felrax Android Camera"
            "runtime" -> "Felrax Android Runtime"
            "native-host" -> "Felrax Android Native Host"
            "native-sdk" -> "Felrax Android Full SDK"
            "webview-runtime" -> "Felrax Android WebView Runtime"
            else -> "Felrax Android $name"
        }
        val centralSourcesJar = tasks.register<Jar>("centralSourcesJar") {
            archiveClassifier.set("sources")
            from(rootProject.file("../LICENSE"))
            from(rootProject.file("../scripts/release/MAVEN_ARTIFACTS_README.md"))
        }
        val centralJavadocJar = tasks.register<Jar>("centralJavadocJar") {
            archiveClassifier.set("javadoc")
            from(rootProject.file("../scripts/release/MAVEN_ARTIFACTS_README.md"))
        }
        extensions.configure<PublishingExtension> {
            repositories {
                maven {
                    name = "nexusFelrax"
                    url = uri(felraxNexusUrl.get())
                    credentials {
                        username = felraxNexusUsername.orNull
                        password = felraxNexusPassword.orNull
                    }
                }
            }
            publications.withType<MavenPublication>().configureEach {
                artifact(centralSourcesJar)
                artifact(centralJavadocJar)
                pom {
                    name.set(artifactTitle)
                    description.set("$artifactTitle binary component")
                    url.set("https://github.com/Somepub/felrax")
                    licenses {
                        license {
                            name.set("Felrax Proprietary SDK License")
                            url.set("https://github.com/Somepub/felrax-maven/blob/main/LICENSE")
                            distribution.set("repo")
                        }
                    }
                    developers {
                        developer {
                            id.set("Somepub")
                            name.set("Felrax")
                            url.set("https://github.com/Somepub")
                        }
                    }
                    scm {
                        connection.set("scm:git:https://github.com/Somepub/felrax.git")
                        developerConnection.set("scm:git:ssh://git@github.com/Somepub/felrax.git")
                        url.set("https://github.com/Somepub/felrax")
                    }
                }
            }
        }
    }
}

allprojects {
    group = "ee.felrax"
    version = "0.1.0-beta2"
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
        ":native-sdk:publishReleasePublicationToFelraxRepository",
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

tasks.register("publishAndroidFullSdkToNexus") {
    group = "felrax sdk"
    description = "Build and publish the full Felrax Android SDK to the Nexus felrax repository"
    dependsOn(
        ":sdk:publishReleasePublicationToNexusFelraxRepository",
        ":ime-glue:publishReleasePublicationToNexusFelraxRepository",
        ":camera:publishReleasePublicationToNexusFelraxRepository",
        ":runtime:publishReleasePublicationToNexusFelraxRepository",
        ":native-host:publishReleasePublicationToNexusFelraxRepository",
        ":native-sdk:publishReleasePublicationToNexusFelraxRepository",
    )
}

tasks.register("publishAndroidPluginSdkToNexus") {
    group = "felrax sdk"
    description = "Build and publish the plugin-only Felrax Android SDK to Nexus"
    dependsOn(":sdk:publishReleasePublicationToNexusFelraxRepository")
}

tasks.register("publishAndroidWebViewSdkToNexus") {
    group = "felrax sdk"
    description = "Build and publish the Felrax Android WebView SDK to Nexus"
    dependsOn(
        ":sdk:publishReleasePublicationToNexusFelraxRepository",
        ":ime-glue:publishReleasePublicationToNexusFelraxRepository",
        ":runtime:publishReleasePublicationToNexusFelraxRepository",
        ":webview-runtime:publishReleasePublicationToNexusFelraxRepository",
    )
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

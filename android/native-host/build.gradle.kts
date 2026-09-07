import org.jetbrains.kotlin.gradle.dsl.JvmTarget
import org.gradle.api.publish.maven.MavenPublication

plugins {
    id("com.android.library")
    id("org.jetbrains.kotlin.android")
    id("maven-publish")
}

android {
    namespace = "ee.felrax.android"
    compileSdk = 36
    defaultConfig { minSdk = 26 }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_11
        targetCompatibility = JavaVersion.VERSION_11
    }
    kotlin.compilerOptions { jvmTarget.set(JvmTarget.JVM_11) }
    publishing { singleVariant("release") { withSourcesJar() } }
}

dependencies {
    api(project(":runtime"))
    implementation(project(":camera"))
    implementation("androidx.core:core-ktx:1.10.1")
    implementation("androidx.documentfile:documentfile:1.0.1")
}

afterEvaluate {
    publishing {
        publications {
            create<MavenPublication>("release") {
                from(components["release"])
                groupId = "ee.felrax"
                artifactId = "felrax-android-native"
                version = project.version.toString()
            }
        }
        repositories {
            maven {
                name = "felrax"
                url = uri(rootProject.layout.buildDirectory.dir("repository"))
            }
        }
    }
}

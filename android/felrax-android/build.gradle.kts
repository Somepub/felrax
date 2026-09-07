import org.gradle.api.publish.maven.MavenPublication
import org.jetbrains.kotlin.gradle.dsl.JvmTarget

plugins {
    id("com.android.library")
    id("org.jetbrains.kotlin.android")
    id("maven-publish")
}

android {
    namespace = "ee.felrax.android.sdk"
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
    api(project(":native-host"))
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
            maven {
                name = "felrax"
                url = uri(rootProject.layout.buildDirectory.dir("repository"))
            }
        }
    }
}

import org.jetbrains.kotlin.gradle.dsl.JvmTarget
import org.gradle.api.publish.maven.MavenPublication

plugins {
    id("com.android.library")
    id("maven-publish")
}

android {
    namespace = "ee.felrax.android.host"
    compileSdk = 37
    defaultConfig { minSdk = 24 }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    kotlin.compilerOptions {
        jvmTarget.set(JvmTarget.JVM_17)
    }
    publishing { singleVariant("release") { withSourcesJar() } }
}

dependencies {
    api(project(":runtime"))
    implementation(project(":camera"))
    implementation(libs.androidx.core.ktx)
    implementation(libs.androidx.documentfile)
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

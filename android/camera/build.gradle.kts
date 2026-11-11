import org.gradle.api.publish.maven.MavenPublication

plugins {
    id("com.android.library")
    id("maven-publish")
}

android {
    namespace = "ee.felrax.android.camera"
    compileSdk = 37

    defaultConfig {
        minSdk = 24
        consumerProguardFiles("consumer-rules.pro")
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    kotlin.compilerOptions {
        jvmTarget.set(org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17)
    }
    publishing { singleVariant("release") }
}

dependencies {
    implementation(libs.androidx.core.ktx)
    implementation(libs.androidx.annotation)
    implementation(libs.play.services.code.scanner)
    implementation(platform(libs.kotlinx.coroutines.bom))
    constraints {
        implementation(libs.play.services.base)
        implementation(libs.play.services.basement)
        implementation(libs.play.services.tasks)
    }
}

afterEvaluate {
    publishing {
        publications {
            create<MavenPublication>("release") {
                from(components["release"])
                groupId = project.group.toString()
                artifactId = "felrax-android-camera"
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

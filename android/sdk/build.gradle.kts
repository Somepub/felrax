import com.google.protobuf.gradle.*
import org.jetbrains.kotlin.gradle.dsl.JvmTarget
import org.gradle.api.publish.maven.MavenPublication

plugins {
    id("com.android.library")
    id("org.jetbrains.kotlin.android")
    id("com.google.protobuf")
    id("maven-publish")
}

val protoSrcDir = project.rootDir.resolve("../proto")

android {
    namespace = "ee.felrax.sdk"
    compileSdk = 35


    defaultConfig {
        minSdk = 24
    }

    buildFeatures {
        aidl = true
    }

    sourceSets {
        getByName("main") {
            aidl.srcDirs("src/main/aidl")
            proto {
                srcDir(protoSrcDir)
            }
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_1_8
        targetCompatibility = JavaVersion.VERSION_1_8
    }

    kotlin {
        compilerOptions {
            jvmTarget.set(JvmTarget.JVM_1_8)
            freeCompilerArgs.add("-Xmetadata-version=1.9.0")
        }
    }
    publishing { singleVariant("release") { withSourcesJar() } }
}

protobuf {
    protoc {
        artifact = "com.google.protobuf:protoc:4.33.4"
    }
    plugins {
        create("grpc") {
            artifact = "io.grpc:protoc-gen-grpc-java:1.78.0"
        }
    }
    generateProtoTasks {
        all().configureEach {
            builtins {
                create("java") {
                    option("lite")
                }
            }
            plugins {
                create("grpc") {
                    option("lite")
                }
            }
        }
    }

}

afterEvaluate {
    publishing {
        publications {
            create<MavenPublication>("release") {
                from(components["release"])
                groupId = "ee.felrax"
                artifactId = "felrax-android-plugin-api"
                version = project.version.toString()
            }
        }
        repositories {
            maven { name = "felrax"; url = uri(rootProject.layout.buildDirectory.dir("repository")) }
        }
    }
}

dependencies {
    implementation("com.google.protobuf:protobuf-javalite:4.33.4")
    implementation("io.grpc:grpc-protobuf-lite:1.78.0")
    implementation("io.grpc:grpc-stub:1.78.0")
    implementation("io.grpc:grpc-okhttp:1.78.0")
}

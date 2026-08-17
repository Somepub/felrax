import org.jetbrains.kotlin.gradle.dsl.JvmTarget

plugins {
    id("com.android.library")
    id("org.jetbrains.kotlin.android")
    id("com.squareup.wire")
}

val protoSrcDir = project.rootDir.resolve("../proto")
val generatedProtoJavaDir = layout.buildDirectory.dir("generated/proto/java").get().asFile

val grpcPluginExe = project.rootDir.resolve("tools/protoc-gen-grpc-java.exe")
val generatedGrpcJavaDir = layout.buildDirectory.dir("generated/grpc/java").get().asFile

tasks.register<Exec>("generateGrpc") {
    inputs.dir(protoSrcDir)
    outputs.dir(generatedGrpcJavaDir)

    // ensure plugin exists
    if (!grpcPluginExe.exists()) {
        throw GradleException("protoc gRPC plugin not found at: $grpcPluginExe. Download protoc-gen-grpc-java and place it there.")
    }

    commandLine(
        "protoc",
        "--proto_path=${protoSrcDir}",
        "--plugin=protoc-gen-grpc-java=${grpcPluginExe}",
        "--grpc-java_out=lite:${generatedGrpcJavaDir}",
        "${protoSrcDir}/felrax_message.proto"
    )
}

tasks.register<Exec>("generateProto") {
    inputs.dir(protoSrcDir)
    outputs.dir(generatedProtoJavaDir)

    commandLine(
        "protoc",
        "--proto_path=${protoSrcDir}",
        "--java_out=lite:${generatedProtoJavaDir}",
        "${protoSrcDir}/felrax_message.proto",
        "${protoSrcDir}/felrax_command.proto",
        "${protoSrcDir}/felrax_group.proto",
        "${protoSrcDir}/felrax_discovery.proto"
    )
}

// Make the Android pre-build depend on this so generated sources exist before compilation
tasks.named("preBuild") {
    dependsOn("generateProto", "generateGrpc")
}

android {
    namespace = "ee.felrax.sdk"
    compileSdk = 34


    defaultConfig {
        minSdk = 26
    }

    buildFeatures {
        aidl = true
    }

    sourceSets {
        getByName("main") {
            aidl.srcDirs("src/main/aidl")
            java.srcDir(generatedProtoJavaDir)
            java.srcDir(generatedGrpcJavaDir)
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
}

wire {
    kotlin {
        android = true
    }
}

dependencies {
    implementation("com.google.protobuf:protobuf-javalite:4.33.4")
    implementation("io.grpc:grpc-protobuf-lite:1.78.0")
    implementation("io.grpc:grpc-stub:1.78.0")
    implementation("io.grpc:grpc-okhttp:1.78.0")
}

import java.io.File
import java.util.zip.ZipFile

fun localSdkZip(): File? {
    val configured = System.getenv("FELRAX_SDK_ZIP")?.let(::File)
    if (configured != null) return configured
    return settingsDir
        .resolve("../../target/felrax-desktop-sdk-0.1.0-beta2.zip")
        .takeIf(File::isFile)
}

fun mavenRepositoryFromSdkZip(zipFile: File): File {
    val repository = settingsDir.resolve(".gradle/felrax-sdk-zip-maven")
    val marker = repository.resolve(".source")
    val source = "${zipFile.canonicalPath}:${zipFile.length()}:${zipFile.lastModified()}"
    if (marker.isFile && marker.readText() == source) return repository

    repository.mkdirs()
    ZipFile(zipFile).use { zip ->
        zip.entries().asSequence().forEach { entry ->
            val markerPath = "/maven/"
            val markerIndex = entry.name.indexOf(markerPath)
            if (entry.isDirectory || markerIndex < 0) return@forEach
            val relative = entry.name.substring(markerIndex + markerPath.length)
            if (relative.isBlank() || relative.contains("..")) return@forEach
            val destination = repository.resolve(relative).canonicalFile
            check(destination.path.startsWith(repository.canonicalPath + File.separator)) {
                "Unsafe Maven path in SDK ZIP: ${entry.name}"
            }
            destination.parentFile.mkdirs()
            zip.getInputStream(entry).use { input ->
                destination.outputStream().use { output -> input.copyTo(output) }
            }
        }
    }
    marker.writeText(source)
    return repository
}

pluginManagement {
    repositories {
        google()
        mavenCentral()
        gradlePluginPortal()
    }
}

val felraxMavenRepository = localSdkZip()?.let(::mavenRepositoryFromSdkZip)
    ?: System.getenv("FELRAX_SDK_MAVEN_DIR")?.let(::File)
    ?: settingsDir.resolve("../../android/build/repository")

dependencyResolutionManagement {
    repositoriesMode.set(RepositoriesMode.FAIL_ON_PROJECT_REPOS)
    repositories {
        maven { url = uri(felraxMavenRepository) }
        google()
        mavenCentral()
    }
}
rootProject.name = "felrax_network_plugin"
include(":app")

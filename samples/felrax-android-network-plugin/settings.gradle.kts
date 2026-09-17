pluginManagement {
    repositories {
        maven { url = uri(settingsDir.resolve("../../build/repository")) }
        google()
        mavenCentral()
        gradlePluginPortal()
    }
}
dependencyResolutionManagement {
    repositoriesMode.set(RepositoriesMode.FAIL_ON_PROJECT_REPOS)
    repositories {
        maven { url = uri(settingsDir.resolve("../../build/repository")) }
        google()
        mavenCentral()
    }
}
rootProject.name = "felrax_network_plugin"
include(":app")

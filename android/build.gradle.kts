plugins {
    id("com.android.library") version "8.13.0" apply false
    id("com.android.application") version "8.13.0" apply false
    id("org.jetbrains.kotlin.android") version "2.3.0" apply false
    id("com.google.protobuf") version "0.9.5" apply false
}

allprojects {
    group = "ee.felrax"
    version = providers.environmentVariable("FELRAX_VERSION").orElse("0.1.0-beta1").get()
}

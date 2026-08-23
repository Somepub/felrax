This example app demonstrates how to run Galileo map as a Rust app on Android.

To run the example install Android Studio with NDK.

Then to build the rust part:

```shell
# Install Cargo NDK
cargo install cargo-ndk

# Install android targets
rustup target add \
    aarch64-linux-android \
    armv7-linux-androideabi \
    x86_64-linux-android \
    i686-linux-android

# Export NDK location. The location and version number on your system may differ from the bellow
export ANDROID_NDK_HOME=~/Android/Sdk/ndk/30.0.14904198/

# Build the Rust JNI library on Windows. This copies only the final app
# library; using cargo-ndk's -o directly can also copy dependency cdylibs.
cd ..
.\build-rust.ps1

# Release build:
.\build-rust.ps1 -Release
```

After that you can run the application from the Android Studio.

#!/usr/bin/env bash
# Build one Linux runner's JNI payload without configuring Gradle.
set -euo pipefail

abi=${1:?expected Android ABI}
case "$abi" in
    arm64-v8a) target=aarch64-linux-android ;;
    armeabi-v7a) target=armv7-linux-androideabi ;;
    x86_64) target=x86_64-linux-android ;;
    x86) target=i686-linux-android ;;
    *) echo "Unsupported Android ABI: $abi" >&2; exit 1 ;;
esac

# ARMv7 has different Rust, Clang and NDK sysroot triples.
clang_target=${target/armv7-/armv7a-}
sysroot_target=${target/armv7-/arm-}
ndk="${ANDROID_NDK_HOME:?}/toolchains/llvm/prebuilt/linux-x86_64"
bin="$ndk/bin"
cc="$bin/${clang_target}24-clang"
cxx_runtime="$ndk/sysroot/usr/lib/$sysroot_target/libc++_shared.so"
for file in "$cc" "$cc++" "$bin/llvm-ar" "$bin/llvm-ranlib" "$cxx_runtime"; do
    test -s "$file" || { echo "Missing NDK file: $file" >&2; exit 1; }
done

cd "$(dirname "$0")/../.."
export CARGO_TARGET_DIR="$PWD/target"
key=${target//-/_}
export "CARGO_TARGET_${key^^}_LINKER=$cc"
export "CC_$key=$cc" "CXX_$key=$cc++"
export "AR_$key=$bin/llvm-ar" "RANLIB_$key=$bin/llvm-ranlib"

df -h .
rustup target add "$target"
# Keep the runtime and embedded engine dependency features independent.
cargo build --locked --release --target "$target" -p felrax-android
cargo build --locked --release --target "$target" -p felrax-android-network-engine

out="target/android-jni/$abi"
mkdir -p "$out"
cp "target/$target/release/libfelrax_android.so" \
   "target/$target/release/libfelrax_android_network_engine.so" \
   "$cxx_runtime" "$out/"

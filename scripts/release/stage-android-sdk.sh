#!/usr/bin/env bash
# Run from the repository root after Gradle publishAndroidFullSdk.
set -euo pipefail

version=$(sed -n '/^\[workspace\.package\]/,/^\[/{s/^version = "\([^"]*\)"/\1/p;}' Cargo.toml)
out="$PWD/target/android-products"
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
mkdir -p "$out" "$stage/maven/ee/felrax"
for module in plugin-api ime camera runtime native sdk; do
    name="felrax-android-$module"
    source_dir="android/build/repository/ee/felrax/$name/$version"
    base="$source_dir/$name-$version"
    for extension in aar pom module; do
        test -s "$base.$extension" || { echo "Missing $base.$extension" >&2; exit 1; }
    done
    if [[ "$module" == runtime ]]; then
        entries=$(unzip -Z1 "$base.aar")
        for abi in arm64-v8a armeabi-v7a x86_64 x86; do
            for lib in felrax_android felrax_android_network_engine; do
                grep -Fx "jni/$abi/lib$lib.so" <<< "$entries"
            done
        done
    fi
    cp "$base.aar" "$out/"
    mkdir -p "$stage/maven/ee/felrax/$name"
    cp -r "$source_dir" "$stage/maven/ee/felrax/$name/"
done
cp -r LICENSE THIRD_PARTY_NOTICES.md third_party_licenses "$stage/"
cd "$stage"
python3 -m zipfile -c "$out/felrax-$version-android-sdk.zip" maven LICENSE THIRD_PARTY_NOTICES.md third_party_licenses

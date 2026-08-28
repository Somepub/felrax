use std::{env, path::PathBuf};

fn main() {
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("manifest directory"));
    let root = manifest.join("../../..");
    let profile = env::var("PROFILE").expect("Cargo profile");
    let filename = if cfg!(target_os = "windows") {
        "felrax_desktop_sdk.dll"
    } else if cfg!(target_os = "macos") {
        "libfelrax_desktop_sdk.dylib"
    } else {
        "libfelrax_desktop_sdk.so"
    };
    let library = env::var_os("FELRAX_DESKTOP_SDK_LIBRARY")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("target").join(profile).join(filename));
    println!("cargo:rerun-if-env-changed=FELRAX_DESKTOP_SDK_LIBRARY");
    println!("cargo:rerun-if-changed={}", library.display());
    if !library.is_file() {
        panic!(
            "Felrax Desktop SDK is missing at {}. Build it with `cargo build -p felrax-desktop-sdk` before building the Tauri host.",
            library.display(),
        );
    }
    println!("cargo:rustc-link-search=native={}", library.parent().expect("SDK parent").display());
    if cfg!(target_os = "windows") {
        println!("cargo:rustc-link-lib=dylib=felrax_desktop_sdk.dll");
    } else {
        println!("cargo:rustc-link-lib=dylib=felrax_desktop_sdk");
    }
    println!("cargo:rustc-env=FELRAX_DESKTOP_SDK_LIBRARY={}", library.display());
    let header = root.join("crates/felrax-desktop-sdk/include/felrax_sdk.h");
    bindgen::Builder::default()
        .header(header.to_string_lossy())
        .allowlist_function("felrax_runtime_.*")
        .allowlist_function("felrax_buffer_free")
        .allowlist_function("felrax_free")
        .allowlist_type("FelraxRuntime")
        .allowlist_type("FelraxBuffer")
        .allowlist_type("FelraxResult")
        .generate()
        .expect("generate Felrax SDK bindings")
        .write_to_file(PathBuf::from(env::var("OUT_DIR").expect("Cargo output directory")).join("felrax_sdk.rs"))
        .expect("write Felrax SDK bindings");
    println!("cargo:rerun-if-changed={}", header.display());
    tauri_build::build()
}

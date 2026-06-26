use std::{env, path::PathBuf};

#[cfg(not(target_os = "android"))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR")?);
    let repo_root = manifest_dir.join("..").join("..").canonicalize()?;
    let profile = env::var("PROFILE").unwrap_or_else(|_| "debug".to_string());

    let lib_dir = repo_root.join("target").join(&profile);
    println!("cargo:rustc-link-search=native={}", lib_dir.display());
    println!("cargo:rustc-link-search=native={}", lib_dir.display());
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../../proto/felrax_message.proto");
    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os == "windows" {
        println!("cargo:rustc-link-lib=dylib=felrax_desktop_sdk.dll");
    } else {
        println!("cargo:rustc-link-lib=dylib=felrax_desktop_sdk");
    }

    tonic_prost_build::configure()
        .build_client(true)
        .build_server(false)
        .compile_protos(&["felrax_message.proto"], &["../../proto"])?;

    let out_path = PathBuf::from(env::var("OUT_DIR").unwrap());

    let header = repo_root
        .join("crate")
        .join("desktop_sdk")
        .join("include")
        .join("felrax_sdk.h");

    bindgen::Builder::default()
        .header(header.to_string_lossy())
        .allowlist_function("felrax_.*")
        .allowlist_type("FelraxResult")
        .allowlist_var("FELRAX_.*")
        .generate()
        .expect("bindgen failed")
        .write_to_file(out_path.join("felrax_sdk.rs"))
        .expect("write failed");

    println!("cargo:rerun-if-changed=build.rs");

    Ok(())
}

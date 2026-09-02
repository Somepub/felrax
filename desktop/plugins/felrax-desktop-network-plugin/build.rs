use std::{env, path::PathBuf};

#[cfg(not(target_os = "android"))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR")?);
    let repo_root = clean_path(manifest_dir.join("..").join("..").join(".."));
    let profile = env::var("PROFILE").unwrap_or_else(|_| "debug".to_string());
    let lib_dir = repo_root.join("target").join(&profile);
    println!("cargo:rustc-link-search=native={}", lib_dir.display());
    println!("cargo:rustc-link-search=native={}", lib_dir.display());
    println!("cargo:rerun-if-changed=build.rs");
    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os == "windows" {
        println!("cargo:rustc-link-lib=dylib=felrax_desktop_sdk.dll");
    } else {
        println!("cargo:rustc-link-lib=dylib=felrax_desktop_sdk");
    }

    eprintln!("repo_root={}", repo_root.display());
    let out_path = PathBuf::from(env::var("OUT_DIR")?);

    let header = repo_root
        .join("crates")
        .join("felrax-desktop-sdk")
        .join("include")
        .join("felrax_sdk.h");

    bindgen::Builder::default()
        .header(header.to_string_lossy())
        .allowlist_function("felrax_.*")
        .allowlist_type("FelraxResult")
        .allowlist_var("FELRAX_.*")
        .generate()
        .map_err(|error| format!("bindgen failed: {error}"))?
        .write_to_file(out_path.join("felrax_sdk.rs"))
        .map_err(|error| format!("failed to write generated SDK bindings: {error}"))?;

    println!("cargo:rerun-if-changed=build.rs");

    Ok(())
}

fn clean_path(path: PathBuf) -> PathBuf {
    path.components().collect()
}

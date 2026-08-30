use std::{env, fs, path::PathBuf};

fn main() {
    tauri_build::build();

    let manifest_dir = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("manifest dir"));
    let repository_root = manifest_dir
        .parent()
        .and_then(|path| path.parent())
        .and_then(|path| path.parent())
        .expect("Felrax repository root")
        .to_owned();
    let sdk_dir = repository_root.join("crates/felrax-desktop-sdk");
    println!(
        "cargo:rerun-if-changed={}",
        sdk_dir.join("Cargo.toml").display()
    );
    println!("cargo:rerun-if-changed={}", sdk_dir.join("src").display());
    println!(
        "cargo:rerun-if-changed={}",
        sdk_dir.join("include").display()
    );
    let profile = env::var("PROFILE").expect("Cargo profile");
    let sdk_target = repository_root.join("target").join(&profile);
    let out_dir = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo output directory"));
    let target_dir = out_dir
        .ancestors()
        .nth(3)
        .expect("Tauri target directory")
        .to_owned();
    let link_dir = target_dir.join("felrax-sdk-link");
    fs::create_dir_all(&link_dir).expect("create SDK link directory");

    let (library_name, import_name) = if cfg!(target_os = "windows") {
        ("felrax_desktop_sdk.dll", Some("felrax_desktop_sdk.dll.lib"))
    } else if cfg!(target_os = "macos") {
        ("libfelrax_desktop_sdk.dylib", None)
    } else {
        ("libfelrax_desktop_sdk.so", None)
    };
    let library = sdk_target.join(library_name);
    if !library.is_file() {
        panic!(
            "Felrax SDK library is missing at {}; run `cargo build -p felrax-desktop-sdk` first",
            library.display()
        );
    }
    println!("cargo:rustc-link-search=native={}", link_dir.display());
    println!("cargo:rustc-link-lib=dylib=felrax_desktop_sdk");
    let runtime_library = target_dir.join(library_name);
    if runtime_library != library && !runtime_library.is_file() {
        fs::copy(&library, runtime_library).expect("stage SDK runtime library");
    }
    if let Some(import_name) = import_name {
        let import = sdk_target.join(import_name);
        if !import.is_file() {
            panic!(
                "Felrax SDK import library is missing at {}",
                import.display()
            );
        }
        fs::copy(import, link_dir.join("felrax_desktop_sdk.lib"))
            .expect("stage SDK import library");
    }
}

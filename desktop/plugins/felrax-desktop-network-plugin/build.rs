use std::{env, path::PathBuf};

#[cfg(not(target_os = "android"))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR")?);
    let repo_root = clean_path(manifest_dir.join("..").join("..").join(".."));
    let profile = env::var("PROFILE").unwrap_or_else(|_| "debug".to_string());
    let proto_dir = repo_root.join("proto");
    let proto_file = proto_dir.join("felrax_message.proto");
    let command_proto_file = proto_dir.join("felrax_command.proto");
    let group_proto_file = proto_dir.join("felrax_group.proto");
    let discovery_proto_file = proto_dir.join("felrax_discovery.proto");

    let lib_dir = repo_root.join("target").join(&profile);
    println!("cargo:rustc-link-search=native={}", lib_dir.display());
    println!("cargo:rustc-link-search=native={}", lib_dir.display());
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed={}", proto_file.display());
    println!("cargo:rerun-if-changed={}", command_proto_file.display());
    println!("cargo:rerun-if-changed={}", group_proto_file.display());
    println!("cargo:rerun-if-changed={}", discovery_proto_file.display());
    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os == "windows" {
        println!("cargo:rustc-link-lib=dylib=felrax_desktop_sdk.dll");
    } else {
        println!("cargo:rustc-link-lib=dylib=felrax_desktop_sdk");
    }

    eprintln!("repo_root={}", repo_root.display());
    eprintln!("proto_dir={}", proto_dir.display());
    eprintln!("proto_file={}", proto_file.display());
    eprintln!("proto_exists={}", proto_file.exists());

    for required in [&proto_file, &discovery_proto_file] {
        if !required.exists() {
            return Err(format!("missing proto file: {}", required.display()).into());
        }
    }

    tonic_prost_build::configure()
        .build_client(true)
        .build_server(false)
        .compile_protos(
            &[
                proto_file.to_string_lossy().as_ref(),
                discovery_proto_file.to_string_lossy().as_ref(),
            ],
            &[proto_dir.to_string_lossy().as_ref()],
        )?;

    let out_path = PathBuf::from(env::var("OUT_DIR").unwrap());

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
        .expect("bindgen failed")
        .write_to_file(out_path.join("felrax_sdk.rs"))
        .expect("write failed");

    println!("cargo:rerun-if-changed=build.rs");

    Ok(())
}

fn clean_path(path: PathBuf) -> PathBuf {
    path.components().collect()
}

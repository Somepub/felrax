//! Build-time configuration for the Felrax network engine.

use std::{env, path::PathBuf};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR")?);
    let repo_root = clean_path(manifest_dir.join("..").join(".."));
    let proto_dir = repo_root.join("proto");
    let message = proto_dir.join("felrax_message.proto");
    let discovery = proto_dir.join("felrax_discovery.proto");

    for proto in [&message, &discovery] {
        println!("cargo:rerun-if-changed={}", proto.display());
    }
    println!("cargo:rerun-if-changed={}", proto_dir.display());

    let message = clean_path(message);
    let discovery = clean_path(discovery);
    let proto_dir = clean_path(proto_dir);
    let mut include_dirs = vec![proto_dir.to_string_lossy().into_owned()];
    if cfg!(target_os = "linux") {
        include_dirs.push("/usr/include".to_owned());
    }
    let include_dirs = include_dirs.iter().map(String::as_str).collect::<Vec<_>>();

    let target_arch = env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
    let build_transport = target_arch != "wasm32";

    tonic_prost_build::configure()
        // Ubuntu 22.04 ships protoc 3.12, which gates proto3 optional fields.
        .protoc_arg("--experimental_allow_proto3_optional")
        .build_client(true)
        .build_server(true)
        .build_transport(build_transport)
        .compile_protos(
            &[
                message.to_string_lossy().as_ref(),
                discovery.to_string_lossy().as_ref(),
            ],
            &include_dirs,
        )?;
    Ok(())
}

fn clean_path(path: PathBuf) -> PathBuf {
    path.components().collect()
}

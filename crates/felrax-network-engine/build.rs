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

    let target_arch = env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
    let build_transport = target_arch != "wasm32";

    tonic_prost_build::configure()
        .build_client(true)
        .build_server(true)
        .build_transport(build_transport)
        .compile_protos(
            &[
                message.to_string_lossy().as_ref(),
                discovery.to_string_lossy().as_ref(),
            ],
            &[proto_dir.to_string_lossy().as_ref()],
        )?;
    Ok(())
}

fn clean_path(path: PathBuf) -> PathBuf {
    path.components().collect()
}

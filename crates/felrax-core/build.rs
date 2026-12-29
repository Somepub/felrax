//! Build-time configuration for the Felrax core.

use std::{env, path::PathBuf};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR")?);
    let proto_dir = manifest_dir.join("../../proto");
    let proto_file = proto_dir.join("felrax_message.proto");
    let discovery_proto_file = proto_dir.join("felrax_discovery.proto");
    let mut include_dirs = vec![proto_dir.clone()];
    if cfg!(target_os = "linux") {
        include_dirs.push(PathBuf::from("/usr/include"));
    }

    prost_build::Config::new()
        .type_attribute(
            ".felrax_message.MapTask",
            "#[derive(serde::Serialize, serde::Deserialize)] #[serde(rename_all = \"camelCase\")]",
        )
        .message_attribute(".felrax_message.MapTask", "#[serde(default)]")
        .message_attribute(
            ".felrax_message.Point",
            "#[derive(serde::Serialize, serde::Deserialize)]",
        )
        // Ubuntu 22.04 ships protoc 3.12, which gates proto3 optional fields.
        .protoc_arg("--experimental_allow_proto3_optional")
        .compile_protos(
            &[proto_file.clone(), discovery_proto_file.clone()],
            &include_dirs,
        )?;

    println!("cargo:rerun-if-changed={}", proto_file.display());
    println!(
        "cargo:rerun-if-changed={}",
        proto_dir.join("felrax_command.proto").display()
    );
    println!(
        "cargo:rerun-if-changed={}",
        proto_dir.join("felrax_group.proto").display()
    );
    println!("cargo:rerun-if-changed={}", discovery_proto_file.display());

    Ok(())
}

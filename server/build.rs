use std::{env, path::PathBuf};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR")?);
    let proto_dir = manifest_dir.join("..").join("proto");
    let proto_file = proto_dir.join("felrax_message.proto");
    let command_proto_file = proto_dir.join("felrax_command.proto");
    let group_proto_file = proto_dir.join("felrax_group.proto");

    println!("cargo:rerun-if-changed={}", proto_file.display());
    println!("cargo:rerun-if-changed={}", command_proto_file.display());
    println!("cargo:rerun-if-changed={}", group_proto_file.display());

    tonic_prost_build::configure()
        .build_client(true)
        .build_server(true)
        .compile_protos(&[&proto_file], &[&proto_dir])?;

    Ok(())
}

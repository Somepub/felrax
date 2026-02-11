use std::{env, path::PathBuf};

fn main() {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let proto_dir = manifest_dir.join("../../proto");
    let proto_file = proto_dir.join("felrax_message.proto");

    prost_build::Config::new()
        .compile_protos(&[proto_file.clone()], &[proto_dir.clone()])
        .unwrap();

    println!("cargo:rerun-if-changed={}", proto_file.display());
}

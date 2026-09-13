use std::{env, error::Error, fs, path::PathBuf};

fn main() -> Result<(), Box<dyn Error>> {
    tauri_build::build();

    let manifest_dir =
        PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").ok_or("CARGO_MANIFEST_DIR is not set")?);
    let repository_root = manifest_dir
        .parent()
        .and_then(|path| path.parent())
        .and_then(|path| path.parent())
        .ok_or("unable to resolve Felrax repository root")?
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
    let profile = env::var("PROFILE")?;
    let sdk_target = repository_root.join("target").join(&profile);
    let out_dir = PathBuf::from(env::var_os("OUT_DIR").ok_or("OUT_DIR is not set")?);
    fs::write(
        out_dir.join("felrax_sdk_bindings.rs"),
        r#"use std::ffi::{c_char, c_void};

#[repr(C)]
pub struct FelraxBuffer {
    pub data: *mut u8,
    pub len: usize,
}

pub type FelraxRuntime = c_void;

unsafe extern "C" {
    pub fn felrax_sdk_abi_version() -> u32;
    pub fn felrax_runtime_start_with_protocol(
        data_dir: *const c_char,
        ipc_namespace: *const c_char,
        gps: bool,
        protocol: u32,
    ) -> *mut FelraxRuntime;
    pub fn felrax_runtime_register_web_ui(
        runtime: *mut FelraxRuntime,
        web_ui_id: *const c_char,
        capabilities_json: *const c_char,
    ) -> bool;
    pub fn felrax_runtime_attach_rest_transport(
        runtime: *mut FelraxRuntime,
        endpoint: *const c_char,
    ) -> bool;
    pub fn felrax_runtime_request(
        runtime: *mut FelraxRuntime,
        request: *const u8,
        request_len: usize,
    ) -> FelraxBuffer;
    pub fn felrax_runtime_wait_event(
        runtime: *mut FelraxRuntime,
        session_id: u64,
        timeout_ms: u64,
    ) -> FelraxBuffer;
    pub fn felrax_runtime_power_snapshot(runtime: *mut FelraxRuntime) -> FelraxBuffer;
    pub fn felrax_runtime_stop(runtime: *mut FelraxRuntime);
    pub fn felrax_buffer_free(buffer: FelraxBuffer);
    pub fn felrax_runtime_last_error() -> *const c_char;
}
"#,
    )?;
    println!(
        "cargo:rerun-if-changed={}",
        sdk_dir.join("include/felrax_sdk.h").display()
    );
    let target_dir = out_dir
        .ancestors()
        .nth(3)
        .ok_or("unable to resolve Tauri target directory")?
        .to_owned();
    let link_dir = target_dir.join("felrax-sdk-link");
    fs::create_dir_all(&link_dir)?;

    let (library_name, import_name) = if cfg!(target_os = "windows") {
        ("felrax_desktop_sdk.dll", Some("felrax_desktop_sdk.dll.lib"))
    } else if cfg!(target_os = "macos") {
        ("libfelrax_desktop_sdk.dylib", None)
    } else {
        ("libfelrax_desktop_sdk.so", None)
    };
    let library = sdk_target.join(library_name);
    if !library.is_file() {
        return Err(format!(
            "Felrax SDK library is missing at {}; run `cargo build -p felrax-desktop-sdk` first",
            library.display()
        )
        .into());
    }
    println!("cargo:rustc-link-search=native={}", link_dir.display());
    println!("cargo:rustc-link-lib=dylib=felrax_desktop_sdk");
    if cfg!(target_os = "linux") {
        println!("cargo:rustc-link-arg=-Wl,-rpath,$ORIGIN");
    }
    let runtime_library = target_dir.join(library_name);
    if runtime_library != library && !runtime_library.is_file() {
        fs::copy(&library, runtime_library)?;
    }
    if let Some(import_name) = import_name {
        let import = sdk_target.join(import_name);
        if !import.is_file() {
            return Err(format!(
                "Felrax SDK import library is missing at {}",
                import.display()
            )
            .into());
        }
        fs::copy(import, link_dir.join("felrax_desktop_sdk.lib"))?;
    }
    Ok(())
}

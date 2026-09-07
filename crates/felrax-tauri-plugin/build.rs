use std::{env, error::Error, fs, path::PathBuf};

fn main() -> Result<(), Box<dyn Error>> {
    let bundled = env::var_os("CARGO_FEATURE_BUNDLED_SDK").is_some();
    let system = env::var_os("CARGO_FEATURE_SYSTEM_SDK").is_some();
    if bundled == system {
        return Err("enable exactly one of bundled-sdk or system-sdk".into());
    }
    if bundled {
        return Ok(());
    }
    println!("cargo:rerun-if-env-changed=FELRAX_DESKTOP_SDK_DIR");

    let manifest_dir =
        PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").ok_or("CARGO_MANIFEST_DIR is not set")?);
    let target = env::var("TARGET")?;
    let profile = env::var("PROFILE")?;
    let packaged_dir = manifest_dir.join("native").join(&target);
    let workspace_root = manifest_dir
        .parent()
        .and_then(|path| path.parent())
        .ok_or("unable to resolve Felrax workspace root")?;
    let workspace_dir = workspace_root.join("target").join(&profile);
    let sdk_dir = env::var_os("FELRAX_DESKTOP_SDK_DIR")
        .map(PathBuf::from)
        .filter(|path| path.is_dir())
        .or_else(|| packaged_dir.is_dir().then_some(packaged_dir))
        .unwrap_or(workspace_dir);

    let (runtime_name, import_names): (&str, &[&str]) = if target.contains("windows") {
        (
            "felrax_desktop_sdk.dll",
            &["felrax_desktop_sdk.lib", "felrax_desktop_sdk.dll.lib"],
        )
    } else if target.contains("apple") {
        ("libfelrax_desktop_sdk.dylib", &[])
    } else {
        ("libfelrax_desktop_sdk.so", &[])
    };
    let runtime = sdk_dir.join(runtime_name);
    if !runtime.is_file() {
        return Err(format!(
            "Felrax Desktop SDK is missing at {}. Install the packaged SDK or set FELRAX_DESKTOP_SDK_DIR",
            runtime.display()
        )
        .into());
    }

    let out_dir = PathBuf::from(env::var_os("OUT_DIR").ok_or("OUT_DIR is not set")?);
    let profile_dir = out_dir
        .ancestors()
        .nth(3)
        .ok_or("unable to resolve Cargo profile directory")?;
    let link_dir = out_dir.join("felrax-sdk-link");
    fs::create_dir_all(&link_dir)?;
    let runtime_destination = profile_dir.join(runtime_name);
    if runtime != runtime_destination {
        fs::copy(&runtime, runtime_destination)?;
    }

    if target.contains("windows") {
        let import = import_names
            .iter()
            .map(|name| sdk_dir.join(name))
            .find(|path| path.is_file())
            .ok_or_else(|| {
                format!(
                    "Felrax Desktop SDK import library is missing from {}",
                    sdk_dir.display()
                )
            })?;
        fs::copy(import, link_dir.join("felrax_desktop_sdk.lib"))?;
    }

    println!("cargo:rustc-link-search=native={}", link_dir.display());
    println!("cargo:rustc-link-search=native={}", sdk_dir.display());
    println!("cargo:rustc-link-lib=dylib=felrax_desktop_sdk");
    if target.contains("linux") {
        println!("cargo:rustc-link-arg=-Wl,-rpath,$ORIGIN");
    } else if target.contains("apple") {
        println!("cargo:rustc-link-arg=-Wl,-rpath,@loader_path");
    }
    Ok(())
}

//! Build-time configuration for the Felrax Tauri plugin.

use std::{
    env, fs,
    path::{Path, PathBuf},
};

fn main() {
    println!("cargo:rerun-if-env-changed=FELRAX_DESKTOP_SDK_DIR");
    println!("cargo:rerun-if-env-changed=FELRAX_DESKTOP_SDK_LIBRARY");

    let target = env::var("TARGET").expect("Cargo always provides TARGET");
    let runtime_name = runtime_library_name(&target);
    let link_name = link_library_name(&target);
    let (sdk_dir, runtime_library) = if let Some(path) = env::var_os("FELRAX_DESKTOP_SDK_LIBRARY") {
        let runtime_library = PathBuf::from(path);
        let sdk_dir = runtime_library
            .parent()
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        (sdk_dir, runtime_library)
    } else {
        let sdk_dir = sdk_directory(&target);
        let runtime_library = sdk_dir.join(runtime_name);
        (sdk_dir, runtime_library)
    };

    if !runtime_library.is_file() {
        panic!(
            "Felrax Desktop SDK library not found for {target}: {}. Prepare assets/common/felrax/lib/{target} before building.",
            runtime_library.display()
        );
    }

    let link_library = sdk_dir.join(link_name);
    if !link_library.is_file() {
        panic!(
            "Felrax Desktop SDK link library not found for {target}: {}",
            link_library.display()
        );
    }

    let version_path = sdk_dir.join("VERSION");
    let version = fs::read_to_string(&version_path).unwrap_or_else(|error| {
        panic!(
            "Felrax Desktop SDK VERSION is missing at {}: {error}",
            version_path.display()
        )
    });
    if version.trim() != env!("CARGO_PKG_VERSION") {
        panic!(
            "Felrax Desktop SDK version {} does not match plugin version {}",
            version.trim(),
            env!("CARGO_PKG_VERSION")
        );
    }

    let out_dir = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR is set by Cargo"));
    let staged_library = out_dir.join(runtime_name);
    fs::copy(&runtime_library, &staged_library).unwrap_or_else(|error| {
        panic!(
            "unable to stage Felrax Desktop SDK library {}: {error}",
            runtime_library.display()
        )
    });
    let staged_link_library = if target.ends_with("-pc-windows-msvc") {
        out_dir.join("felrax_desktop_sdk.lib")
    } else {
        out_dir.join(link_name)
    };
    if link_library != runtime_library {
        fs::copy(&link_library, &staged_link_library).unwrap_or_else(|error| {
            panic!(
                "unable to stage Felrax Desktop SDK link library {}: {error}",
                link_library.display()
            )
        });
    }

    if let Ok(profile) = env::var("PROFILE")
        && let Some(profile_dir) = out_dir
            .ancestors()
            .find(|path| path.file_name().and_then(|name| name.to_str()) == Some(profile.as_str()))
    {
        fs::copy(&runtime_library, profile_dir.join(runtime_name)).unwrap_or_else(|error| {
            panic!("unable to stage Felrax Desktop SDK runtime next to application: {error}")
        });
    }

    println!("cargo:rerun-if-changed={}", link_library.display());
    println!("cargo:rerun-if-changed={}", runtime_library.display());
    println!("cargo:rerun-if-changed={}", version_path.display());
    println!("cargo:rustc-link-search=native={}", out_dir.display());
    println!("cargo:rustc-link-lib=dylib=felrax_desktop_sdk");
    if target.ends_with("-unknown-linux-gnu") {
        println!("cargo:rustc-link-arg=-Wl,-rpath,$ORIGIN");
    }
}

fn runtime_library_name(target: &str) -> &'static str {
    match target {
        "x86_64-unknown-linux-gnu" | "aarch64-unknown-linux-gnu" => "libfelrax_desktop_sdk.so",
        "x86_64-pc-windows-gnu" | "x86_64-pc-windows-msvc" | "aarch64-pc-windows-msvc" => {
            "felrax_desktop_sdk.dll"
        }
        _ => panic!(
            "felrax-tauri-plugin does not support target {target}; supported targets are x86_64/aarch64 Linux GNU and x86_64/aarch64 Windows"
        ),
    }
}

fn link_library_name(target: &str) -> &'static str {
    match target {
        "x86_64-unknown-linux-gnu" | "aarch64-unknown-linux-gnu" => "libfelrax_desktop_sdk.so",
        "x86_64-pc-windows-gnu" => "libfelrax_desktop_sdk.dll.a",
        "x86_64-pc-windows-msvc" | "aarch64-pc-windows-msvc" => "felrax_desktop_sdk.dll.lib",
        _ => panic!(
            "felrax-tauri-plugin does not support target {target}; supported targets are x86_64/aarch64 Linux GNU, x86_64 Windows GNU, and x86_64/aarch64 Windows MSVC"
        ),
    }
}

fn sdk_directory(target: &str) -> PathBuf {
    if let Some(path) = env::var_os("FELRAX_DESKTOP_SDK_DIR") {
        let configured = PathBuf::from(path);
        let mut candidates = vec![configured.clone()];
        if configured.is_relative() {
            if let Ok(current_dir) = env::current_dir() {
                candidates.extend(
                    current_dir
                        .ancestors()
                        .map(|ancestor| ancestor.join(&configured)),
                );
            }
            if let Some(out_dir) = env::var_os("OUT_DIR") {
                let out_dir = PathBuf::from(out_dir);
                candidates.extend(
                    out_dir
                        .ancestors()
                        .map(|ancestor| ancestor.join(&configured)),
                );
                if let Some(project_root) = target_directory_parent(&out_dir) {
                    candidates.push(project_root.join(&configured));
                }
            }
        }
        for candidate in candidates {
            if candidate.join("VERSION").is_file() {
                return candidate;
            }
            let target_directory = candidate.join(target);
            if target_directory.join("VERSION").is_file() {
                return target_directory;
            }
        }
        panic!(
            "FELRAX_DESKTOP_SDK_DIR is not a prepared SDK directory: {}",
            configured.display()
        );
    }

    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let version = env!("CARGO_PKG_VERSION");
    let mut candidates = vec![
        manifest_dir
            .join("../../target/felrax-dist/desktop")
            .join(target),
        manifest_dir
            .join("../../target")
            .join(version)
            .join("desktop")
            .join(target),
    ];

    let mut roots = vec![manifest_dir];
    if let Ok(current_dir) = env::current_dir() {
        roots.push(current_dir);
    }
    for root in roots {
        append_asset_candidates(&mut candidates, &root, target);
    }
    if let Some(out_dir) = env::var_os("OUT_DIR") {
        let out_dir = PathBuf::from(out_dir);
        append_asset_candidates(&mut candidates, &out_dir, target);
        if let Some(project_root) = target_directory_parent(&out_dir) {
            append_asset_candidates(&mut candidates, project_root, target);
        }
    }

    candidates
        .into_iter()
        .find(|candidate| candidate.join("VERSION").is_file())
        .unwrap_or_else(|| {
            panic!(
                "Felrax Desktop SDK was not prepared for {target}. Run `felrax-cli build desktop --target {target}` from the workspace root, or set FELRAX_DESKTOP_SDK_DIR to the target SDK directory."
            )
        })
}

fn append_asset_candidates(candidates: &mut Vec<PathBuf>, root: &Path, target: &str) {
    for ancestor in root.ancestors() {
        let asset_root = ancestor.join("assets/common/felrax/lib");
        candidates.push(asset_root.join(target));
        candidates.push(asset_root);
        if ancestor.file_name().and_then(|name| name.to_str()) == Some("target")
            && let Some(project_root) = ancestor.parent()
        {
            let asset_root = project_root.join("assets/common/felrax/lib");
            candidates.push(asset_root.join(target));
            candidates.push(asset_root);
        }
    }
}

fn target_directory_parent(path: &Path) -> Option<&Path> {
    path.ancestors()
        .find(|ancestor| ancestor.file_name().and_then(|name| name.to_str()) == Some("target"))
        .and_then(Path::parent)
}

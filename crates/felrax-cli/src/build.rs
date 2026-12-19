use super::versioning;
use super::{
    AndroidProduct, DesktopProductsBuildArgs, append_rustflag, gradle, npm_command, run_step,
    rust_host_target,
};
use anyhow::{Context as _, Result, bail};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

pub(super) fn build_wasm(workspace: &Path, options: &[String]) -> Result<()> {
    let script = workspace.join("crates/felrax-wasm-sdk/build-wasm.sh");
    if !script.is_file() {
        bail!("WASM build script not found at {}", script.display());
    }

    #[cfg(windows)]
    let mut command = {
        let mut command = Command::new(windows_bash()?);
        command.arg("crates/felrax-wasm-sdk/build-wasm.sh");
        command
    };

    #[cfg(not(windows))]
    let mut command = Command::new(&script);

    command.args(options).current_dir(workspace);
    run_step("Building Felrax WASM", &mut command)
        .with_context(|| format!("WASM build script failed: {}", script.display()))
}

pub(super) fn build_npm(workspace: &Path, options: &[String]) -> Result<()> {
    build_wasm(workspace, options)?;

    let source = workspace.join("crates/felrax-wasm-sdk");
    let generated = source.join("pkg");
    let dist = workspace.join("target/felrax-dist/npm");
    let package = dist.join("package");
    if dist.is_dir() {
        fs::remove_dir_all(&dist)
            .with_context(|| format!("remove previous npm output {}", dist.display()))?;
    }
    fs::create_dir_all(&package)
        .with_context(|| format!("create npm output {}", package.display()))?;

    for filename in [
        "felrax-plugin.js",
        "felrax-plugin.d.ts",
        "felrax-host.js",
        "felrax-runtime.js",
        "felrax-websocket-transport.js",
    ] {
        copy_required(&source.join(filename), &package.join(filename))?;
    }
    for filename in [
        "felrax_wasm_sdk.js",
        "felrax_wasm_sdk.d.ts",
        "felrax_wasm_sdk_bg.wasm",
        "felrax_wasm_sdk_bg.wasm.d.ts",
    ] {
        copy_required(&generated.join(filename), &package.join(filename))?;
    }

    let manifest_path = source.join("package.json");
    let mut manifest: serde_json::Value = serde_json::from_slice(
        &fs::read(&manifest_path)
            .with_context(|| format!("read npm manifest {}", manifest_path.display()))?,
    )
    .context("parse npm manifest")?;
    let version = versioning::workspace_version(workspace)?;
    manifest["version"] = serde_json::Value::String(version.clone());
    manifest["exports"]["./wasm"] = serde_json::Value::String("./felrax_wasm_sdk.js".into());
    manifest["files"] = serde_json::json!([
        "felrax-plugin.js",
        "felrax-plugin.d.ts",
        "felrax-host.js",
        "felrax-runtime.js",
        "felrax-websocket-transport.js",
        "felrax_wasm_sdk.js",
        "felrax_wasm_sdk.d.ts",
        "felrax_wasm_sdk_bg.wasm",
        "felrax_wasm_sdk_bg.wasm.d.ts"
    ]);
    fs::write(
        package.join("package.json"),
        format!("{}\n", serde_json::to_string_pretty(&manifest)?),
    )
    .context("write packaged npm manifest")?;

    let mut pack = Command::new(npm_command());
    pack.args(["pack", "--pack-destination"])
        .arg(&dist)
        .current_dir(&package);
    run_step("Packing Felrax npm SDK", &mut pack)?;
    println!("Felrax npm SDK: {} (version {version})", dist.display());
    Ok(())
}

fn copy_required(source: &Path, destination: &Path) -> Result<()> {
    if !source.is_file() {
        bail!("required build output is missing: {}", source.display());
    }
    fs::copy(source, destination).with_context(|| {
        format!(
            "copy build output {} to {}",
            source.display(),
            destination.display()
        )
    })?;
    Ok(())
}

pub(crate) fn build_desktop(workspace: &Path, options: &[String]) -> Result<()> {
    let mut release = false;
    let mut target = None::<String>;
    let mut index = 0;
    while index < options.len() {
        match options[index].as_str() {
            "--release" => release = true,
            "--debug" => release = false,
            "--target" => {
                index += 1;
                target = Some(
                    options
                        .get(index)
                        .context("--target requires a Rust target triple")?
                        .clone(),
                );
            }
            value if value.starts_with("--target=") => {
                target = Some(value["--target=".len()..].to_owned());
            }
            _ => bail!("usage: felrax-cli build desktop [--debug|--release] [--target <triple>]"),
        }
        index += 1;
    }

    let target_triple = target.clone().map(Ok).unwrap_or_else(rust_host_target)?;
    let cross_windows_msvc = target_triple.ends_with("-pc-windows-msvc") && !cfg!(windows);
    let mut cargo = Command::new("cargo");
    if cross_windows_msvc {
        cargo.args(["xwin", "build"]);
        if target_triple == "x86_64-pc-windows-msvc" {
            super::configure_xwin_mozjpeg(&mut cargo);
        }
    } else {
        cargo.arg("build");
    }
    cargo.args(["-p", "felrax-desktop-sdk"]);
    append_rustflag(&mut cargo, "-C debug-assertions=no");
    if target_triple.ends_with("-windows-gnu") {
        cargo.env(format!("CXXSTDLIB_{}", target_triple.replace('-', "_")), "");
        for flag in [
            "-C link-arg=-static",
            "-C link-arg=-Wl,-Bstatic",
            "-C link-arg=-Wl,--start-group",
            "-C link-arg=-lstdc++",
            "-C link-arg=-lgcc_eh",
            "-C link-arg=-lgcc",
            "-C link-arg=-lmingw32",
            "-C link-arg=-lmingwex",
            "-C link-arg=-lmsvcrt",
            "-C link-arg=-lkernel32",
            "-C link-arg=-Wl,--end-group",
            "-C link-arg=-Wl,-Bdynamic",
        ] {
            append_rustflag(&mut cargo, flag);
        }
    }
    if release {
        cargo.arg("--release");
    }
    if let Some(target) = &target {
        cargo.args(["--target", target]);
    }
    cargo.current_dir(workspace);
    run_step("Building Felrax Desktop SDK", &mut cargo)?;

    let profile = if release { "release" } else { "debug" };
    let target_name = target_triple.as_str();
    let library_stem = "felrax_desktop_sdk";
    let filename = if target_name.contains("windows") || (target.is_none() && cfg!(windows)) {
        format!("{library_stem}.dll")
    } else if target_name.contains("apple") || (target.is_none() && cfg!(target_os = "macos")) {
        format!("lib{library_stem}.dylib")
    } else {
        format!("lib{library_stem}.so")
    };
    let mut build_dir = workspace.join("target");
    if target.is_some() {
        build_dir.push(&target_triple);
    }
    build_dir.push(profile);
    let library = build_dir.join(&filename);
    if !library.is_file() {
        bail!(
            "Cargo succeeded but the SDK library is missing at {}",
            library.display()
        );
    }

    let header = workspace.join("crates/felrax-desktop-sdk/include/felrax_sdk.h");
    let header_name = "felrax_sdk.h";
    if !header.is_file() {
        bail!("Felrax SDK header is missing at {}", header.display());
    }

    let stage = workspace
        .join("target/felrax-dist/desktop")
        .join(&target_triple);
    if stage.is_dir() {
        fs::remove_dir_all(&stage)
            .with_context(|| format!("remove previous Desktop SDK output {}", stage.display()))?;
    }
    fs::create_dir_all(&stage)
        .with_context(|| format!("create Desktop SDK output {}", stage.display()))?;
    copy_required(&library, &stage.join(&filename))?;
    copy_required(&header, &stage.join(header_name))?;
    fs::write(
        stage.join("VERSION"),
        format!("{}\n", versioning::workspace_version(workspace)?),
    )?;
    for auxiliary in [
        format!("{library_stem}.dll.lib"),
        format!("lib{library_stem}.dll.a"),
        format!("{library_stem}.lib"),
    ] {
        let source = build_dir.join(&auxiliary);
        if source.is_file() {
            fs::copy(&source, stage.join(auxiliary))
                .with_context(|| format!("copy Desktop SDK auxiliary file {}", source.display()))?;
        }
    }

    let bytes = fs::metadata(&library)
        .map(|metadata| metadata.len())
        .unwrap_or_default();
    println!(
        "Felrax Desktop SDK: {} ({:.1} MiB)",
        library.display(),
        bytes as f64 / (1024.0 * 1024.0)
    );
    println!("Felrax SDK header:  {}", header.display());
    println!("Felrax Desktop SDK package: {}", stage.display());
    Ok(())
}

pub(super) fn build_desktop_products(
    workspace: &Path,
    args: &DesktopProductsBuildArgs,
) -> Result<()> {
    let (build_windows, build_linux) = if args.windows {
        (true, false)
    } else if args.linux {
        (false, true)
    } else if cfg!(target_os = "windows") {
        (true, false)
    } else if cfg!(target_os = "linux") {
        (false, true)
    } else {
        bail!(
            "choose --windows or --linux; desktop product packaging is supported on Windows and Linux"
        )
    };

    if build_windows && !cfg!(target_os = "windows") {
        bail!("Windows products must be built on Windows; use `--linux` on Linux")
    }
    if build_linux && !cfg!(target_os = "linux") {
        bail!("Linux products must be built on Linux; use `--windows` on Windows")
    }

    let version = args
        .version
        .clone()
        .unwrap_or(versioning::workspace_version(workspace)?);
    if version.trim().is_empty() {
        bail!("product version cannot be empty")
    }

    let output = if args.output.is_absolute() {
        args.output.clone()
    } else {
        workspace.join(&args.output)
    };
    fs::create_dir_all(&output)
        .with_context(|| format!("create desktop product output {}", output.display()))?;

    let binary = build_desktop_product_binary(workspace)?;
    if build_windows {
        package_windows_desktop(workspace, &binary, &version, &output)?;
    }
    if build_linux {
        package_linux_desktop(workspace, &binary, &version, &output)?;
    }

    println!("Felrax desktop products: {}", output.display());
    Ok(())
}

fn build_desktop_product_binary(workspace: &Path) -> Result<PathBuf> {
    let mut cargo = Command::new("cargo");
    cargo
        .args(["build", "--locked", "--release", "-p", "felrax-desktop"])
        .current_dir(workspace);
    run_step("Building Felrax desktop executable", &mut cargo)?;

    let target_dir = env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .map(|path| {
            if path.is_absolute() {
                path
            } else {
                workspace.join(path)
            }
        })
        .unwrap_or_else(|| workspace.join("target"));
    let binary = target_dir
        .join("release")
        .join(format!("felrax-desktop{}", env::consts::EXE_SUFFIX));
    if !binary.is_file() {
        bail!(
            "Cargo succeeded but the desktop executable is missing at {}",
            binary.display()
        );
    }
    Ok(binary)
}

fn package_windows_desktop(
    workspace: &Path,
    binary: &Path,
    version: &str,
    output: &Path,
) -> Result<()> {
    let installer_script = workspace.join("desktop/packaging/windows/Felrax.iss");
    let icon = workspace.join("crates/felrax-core/assets/imgs/felrax.ico");
    let source_dir = binary
        .parent()
        .context("desktop executable has no parent directory")?;
    let iscc_path = inno_setup_compiler()?;
    let mut iscc = Command::new(iscc_path);
    iscc.args([
        format!("/DAppVersion={version}"),
        format!("/DSourceDir={}", source_dir.display()),
        format!("/DIconPath={}", icon.display()),
        format!("/DOutputDir={}", output.display()),
    ])
    .arg(installer_script)
    .current_dir(workspace);
    run_step("Building Felrax Windows installer", &mut iscc)?;

    let installer = output.join(format!("felrax-{version}-windows-x86_64-installer.exe"));
    if !installer.is_file() {
        bail!(
            "Inno Setup succeeded but no installer was produced at {}",
            installer.display()
        );
    }
    println!("Felrax Windows installer: {}", installer.display());
    Ok(())
}

fn inno_setup_compiler() -> Result<PathBuf> {
    let path_entries = env::var_os("PATH")
        .into_iter()
        .flat_map(|paths| env::split_paths(&paths).collect::<Vec<_>>());
    for directory in path_entries {
        for filename in ["iscc.exe", "iscc"] {
            let candidate = directory.join(filename);
            if candidate.is_file() {
                return Ok(candidate);
            }
        }
    }

    #[cfg(windows)]
    {
        for root in [
            env::var_os("ProgramFiles"),
            env::var_os("ProgramFiles(x86)"),
        ]
        .into_iter()
        .flatten()
        {
            for folder in ["Inno Setup 6", "Inno Setup 7"] {
                let candidate = PathBuf::from(&root).join(folder).join("ISCC.exe");
                if candidate.is_file() {
                    return Ok(candidate);
                }
            }
        }
    }

    bail!(
        "Inno Setup compiler ISCC.exe was not found. Install it with `choco install innosetup --yes` from an elevated PowerShell, then run this command again."
    )
}

fn package_linux_desktop(
    workspace: &Path,
    binary: &Path,
    version: &str,
    output: &Path,
) -> Result<()> {
    let arch = match env::consts::ARCH {
        "x86_64" | "aarch64" => env::consts::ARCH,
        other => bail!("Linux packaging does not support architecture {other}"),
    };
    let script = workspace.join("scripts/release/package-linux-desktop.sh");
    let mut package = Command::new("bash");
    package
        .arg(script)
        .arg("--binary")
        .arg(binary)
        .arg("--version")
        .arg(version)
        .arg("--arch")
        .arg(arch)
        .arg("--output")
        .arg(output)
        .current_dir(workspace);
    run_step("Building Felrax Linux products", &mut package)?;

    for suffix in ["deb", "rpm", "pkg.tar.zst", "tar.gz"] {
        let product = output.join(format!("felrax-{version}-linux-{arch}.{suffix}"));
        if product.is_file() {
            println!("Felrax Linux product: {}", product.display());
        } else if suffix == "tar.gz" {
            bail!(
                "Linux packaging succeeded but no product was produced at {}",
                product.display()
            );
        }
    }
    Ok(())
}

pub(super) fn build_android_debug(workspace: &Path, product: AndroidProduct) -> Result<()> {
    // The full SDK is a set of AARs. Assembling only the facade omits its dependencies.
    let modules: &[&str] = match product {
        AndroidProduct::Plugin => &["sdk"],
        AndroidProduct::Full | AndroidProduct::All => &[
            "sdk",
            "ime-glue",
            "camera",
            "runtime",
            "native-host",
            "native-sdk",
        ],
    };
    let android = workspace.join("android");
    let mut command = gradle(&android)?;
    command.args(modules.iter().map(|name| format!(":{name}:assembleDebug")));
    run_step("Building debug Android SDK AARs", &mut command)?;
    for name in modules {
        let aar = android.join(format!("{name}/build/outputs/aar/{name}-debug.aar"));
        if !aar.is_file() {
            bail!(
                "Gradle succeeded but no debug AAR was produced at {}",
                aar.display()
            );
        }
        println!("Debug Android SDK: {}", aar.display());
    }
    Ok(())
}

pub(super) fn build_android_release(workspace: &Path, product: AndroidProduct) -> Result<()> {
    let android = workspace.join("android");
    if !android.is_dir() {
        bail!("Android project not found at {}", android.display());
    }

    publish_android_product(workspace, product)?;

    let version = versioning::workspace_version(workspace)?;
    let artifact = product.artifact();
    let aar = android.join(format!(
        "build/repository/ee/felrax/{artifact}/{version}/{artifact}-{version}.aar"
    ));
    if !aar.is_file() {
        bail!(
            "Gradle succeeded but no AAR was produced at {}",
            aar.display()
        );
    }
    println!(
        "Felrax Android SDK: ee.felrax:{artifact}:{version}\nLocal Maven artifact: {}",
        aar.display()
    );
    Ok(())
}

fn publish_android_product(workspace: &Path, product: AndroidProduct) -> Result<()> {
    let android = workspace.join("android");
    let mut command = gradle(&android)?;
    command.arg(product.task());
    run_step("Building Felrax Android SDK locally", &mut command)
}

#[cfg(windows)]
fn windows_bash() -> Result<PathBuf> {
    if let Some(path) = env::var_os("PATH")
        .into_iter()
        .flat_map(|paths| env::split_paths(&paths).collect::<Vec<_>>())
        .map(|directory| directory.join("bash.exe"))
        .find(|path| path.is_file())
    {
        return Ok(path);
    }

    let candidates = [
        env::var_os("ProgramFiles").map(|root| PathBuf::from(root).join("Git/bin/bash.exe")),
        env::var_os("ProgramFiles(x86)").map(|root| PathBuf::from(root).join("Git/bin/bash.exe")),
        env::var_os("LOCALAPPDATA")
            .map(|root| PathBuf::from(root).join("Programs/Git/bin/bash.exe")),
    ];
    candidates
        .into_iter()
        .flatten()
        .find(|path| path.is_file())
        .context("Git Bash is required to build Felrax WASM on Windows")
}

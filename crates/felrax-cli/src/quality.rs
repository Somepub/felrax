//! Rust formatting, lint, and test commands shared with CI.

use anyhow::{Context as _, Result, bail};
use clap::ValueEnum;
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

const CI_TOOLCHAIN: &str = "1.96.0";
const WINDOWS_GNU_TARGET: &str = "x86_64-pc-windows-gnu";
const WINDOWS_MSVC_TARGET: &str = "x86_64-pc-windows-msvc";
const ANDROID_ARM64_TARGET: &str = "aarch64-linux-android";

const WORKSPACE_PACKAGES: &[&str] = &[
    "felrax-egui",
    "felrax-core",
    "felrax-network-engine",
    "felrax-network-plugin",
    "felrax",
    "felrax-desktop-sdk",
    "felrax-tauri-plugin",
    "felrax-wasm-sdk",
    "felrax-server",
    "felrax-desktop",
    "felrax-android",
];

const TEST_PACKAGES: &[&str] = &[
    "felrax-core",
    "felrax-egui",
    "felrax-server",
    "felrax-network-engine",
    "felrax-network-plugin",
];

const ANDROID_TEST_PACKAGES: &[&str] = &[
    "felrax-core",
    "felrax-egui",
    "felrax-network-engine",
    "felrax-network-plugin",
    "felrax-android",
];

const ANDROID_CLIPPY_PACKAGES: &[&str] = &[
    "felrax-core",
    "felrax-egui",
    "felrax-network-engine",
    "felrax-network-plugin",
    "felrax-android",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum Platform {
    Host,
    All,
    Linux,
    Windows,
    Android,
}

impl Platform {
    fn label(self) -> &'static str {
        match self {
            Self::Host => "host platform",
            Self::All => "all platforms",
            Self::Linux => "Linux",
            Self::Windows => "Windows",
            Self::Android => "Android",
        }
    }
}

#[derive(Clone, Debug)]
struct CheckTarget {
    platform: Platform,
    triple: String,
    use_xwin: bool,
}

pub fn lint(workspace: &Path, platform: Platform) -> Result<()> {
    let ran_linux_in_wsl = run_linux_in_wsl(workspace, platform, QualityCommand::Lint, false)?;
    if platform == Platform::Linux && ran_linux_in_wsl {
        return Ok(());
    }
    check_format(workspace)?;
    let targets = check_targets(platform, false)?;
    for target in &targets {
        run_lint_for_target(workspace, target)?;
    }
    println!("Formatting and Clippy passed for {}.", platform.label());
    Ok(())
}

pub fn test(workspace: &Path, platform: Platform) -> Result<()> {
    let ran_linux_in_wsl = run_linux_in_wsl(workspace, platform, QualityCommand::Test, false)?;
    if platform == Platform::Linux && ran_linux_in_wsl {
        return Ok(());
    }
    let targets = check_targets(platform, true)?;
    for target in &targets {
        ensure_target_installed(&target.triple)?;
        let packages = if target.platform == Platform::Android {
            ANDROID_TEST_PACKAGES
        } else {
            TEST_PACKAGES
        };
        let mut tests = cargo_for_target(workspace, target, true)?;
        tests.args(["test", "--locked"]);
        append_target(&mut tests, target);
        for package in packages {
            tests.args(["--package", package]);
        }
        run_step(
            &format!("Running {} Rust tests", target.platform.label()),
            &mut tests,
        )?;
    }
    println!("Rust tests passed for {}.", platform.label());
    Ok(())
}

pub fn clippy(workspace: &Path, platform: Platform, fix: bool) -> Result<()> {
    let ran_linux_in_wsl = run_linux_in_wsl(workspace, platform, QualityCommand::Clippy, fix)?;
    if platform == Platform::Linux && ran_linux_in_wsl {
        return Ok(());
    }
    let targets = check_targets(platform, false)?;
    for target in &targets {
        ensure_target_installed(&target.triple)?;
        if fix {
            run_clippy_fix(workspace, target)?;
        }
        run_strict_clippy(workspace, target)?;
    }
    println!("Clippy passed without warnings for {}.", platform.label());
    Ok(())
}

#[derive(Clone, Copy)]
enum QualityCommand {
    Lint,
    Test,
    Clippy,
}

fn run_linux_in_wsl(
    workspace: &Path,
    platform: Platform,
    quality_command: QualityCommand,
    fix: bool,
) -> Result<bool> {
    if env::consts::OS != "windows" || !matches!(platform, Platform::Linux | Platform::All) {
        return Ok(false);
    }

    let command_name = match quality_command {
        QualityCommand::Lint => "lint",
        QualityCommand::Test => "test",
        QualityCommand::Clippy => "clippy",
    };
    let mut command = Command::new("wsl.exe");
    command.args(["--cd"]).arg(workspace).args([
        "--exec",
        "cargo",
        &format!("+{CI_TOOLCHAIN}"),
        "run",
        "--locked",
        "--no-default-features",
        "--package",
        "felrax",
        "--",
        command_name,
        "--platform",
        "linux",
    ]);
    if fix && matches!(quality_command, QualityCommand::Clippy) {
        command.arg("--fix");
    }
    run_step(
        &format!("Running Linux {command_name} checks in WSL"),
        &mut command,
    )?;
    Ok(true)
}

fn check_format(workspace: &Path) -> Result<()> {
    let mut format = cargo(workspace);
    format.arg("fmt");
    for package in WORKSPACE_PACKAGES {
        format.args(["--package", package]);
    }
    format.args(["--", "--check"]);
    run_step("Checking Rust formatting", &mut format)?;

    let mut integration_format = cargo(workspace);
    integration_format.args([
        "fmt",
        "--manifest-path",
        "tools/tak-integration/Cargo.toml",
        "--",
        "--check",
    ]);
    run_step(
        "Checking TAK integration formatting",
        &mut integration_format,
    )
}

fn run_lint_for_target(workspace: &Path, target: &CheckTarget) -> Result<()> {
    ensure_target_installed(&target.triple)?;
    let mut workspace_clippy = cargo_for_target(workspace, target, false)?;
    workspace_clippy.arg("clippy");
    append_target(&mut workspace_clippy, target);
    append_clippy_packages(&mut workspace_clippy, target);
    append_clippy_features(&mut workspace_clippy, target);
    workspace_clippy.args([
        "--locked",
        "--all-targets",
        "--no-deps",
        "--",
        "-D",
        "clippy::correctness",
        "-D",
        "clippy::suspicious",
    ]);
    run_step(
        &format!("Linting workspace for {}", target.platform.label()),
        &mut workspace_clippy,
    )?;

    if target.platform != Platform::Android {
        let mut strict_clippy = cargo_for_target(workspace, target, false)?;
        strict_clippy.arg("clippy");
        append_target(&mut strict_clippy, target);
        strict_clippy.args([
            "--locked",
            "--no-deps",
            "--all-targets",
            "--package",
            "felrax-server",
            "--package",
            "felrax-network-engine",
            "--package",
            "felrax-network-plugin",
            "--",
            "-D",
            "warnings",
        ]);
        run_step(
            &format!(
                "Strictly linting server and network crates for {}",
                target.platform.label()
            ),
            &mut strict_clippy,
        )?;
    }

    if target.platform == Platform::Android {
        return Ok(());
    }
    let mut integration_clippy = cargo_for_target(workspace, target, false)?;
    integration_clippy.arg("clippy");
    append_target(&mut integration_clippy, target);
    integration_clippy.args([
        "--locked",
        "--manifest-path",
        "tools/tak-integration/Cargo.toml",
        "--all-targets",
        "--no-deps",
        "--",
        "-D",
        "warnings",
    ]);
    run_step(
        &format!(
            "Strictly linting TAK integration for {}",
            target.platform.label()
        ),
        &mut integration_clippy,
    )
}

fn run_clippy_fix(workspace: &Path, target: &CheckTarget) -> Result<()> {
    let mut workspace_fix = cargo_for_target(workspace, target, false)?;
    workspace_fix.arg("clippy");
    append_target(&mut workspace_fix, target);
    append_clippy_packages(&mut workspace_fix, target);
    append_clippy_features(&mut workspace_fix, target);
    workspace_fix.args([
        "--locked",
        "--fix",
        "--allow-dirty",
        "--allow-staged",
        "--all-targets",
        "--no-deps",
    ]);
    run_step(
        &format!(
            "Applying Clippy fixes for {} workspace",
            target.platform.label()
        ),
        &mut workspace_fix,
    )?;

    if target.platform == Platform::Android {
        return Ok(());
    }
    let mut integration_fix = cargo_for_target(workspace, target, false)?;
    integration_fix.args([
        "clippy",
        "--locked",
        "--fix",
        "--allow-dirty",
        "--allow-staged",
        "--manifest-path",
        "tools/tak-integration/Cargo.toml",
        "--all-targets",
        "--no-deps",
    ]);
    append_target(&mut integration_fix, target);
    run_step(
        &format!(
            "Applying Clippy fixes for TAK integration ({})",
            target.platform.label()
        ),
        &mut integration_fix,
    )
}

fn run_strict_clippy(workspace: &Path, target: &CheckTarget) -> Result<()> {
    let mut workspace_clippy = cargo_for_target(workspace, target, false)?;
    workspace_clippy.arg("clippy");
    append_target(&mut workspace_clippy, target);
    append_clippy_packages(&mut workspace_clippy, target);
    append_clippy_features(&mut workspace_clippy, target);
    workspace_clippy.args([
        "--locked",
        "--all-targets",
        "--no-deps",
        "--",
        "-D",
        "warnings",
    ]);
    run_step(
        &format!(
            "Checking {} Clippy and compiler warnings",
            target.platform.label()
        ),
        &mut workspace_clippy,
    )?;

    if target.platform == Platform::Android {
        return Ok(());
    }
    let mut integration_clippy = cargo_for_target(workspace, target, false)?;
    integration_clippy.arg("clippy");
    append_target(&mut integration_clippy, target);
    integration_clippy.args([
        "--locked",
        "--manifest-path",
        "tools/tak-integration/Cargo.toml",
        "--all-targets",
        "--no-deps",
        "--",
        "-D",
        "warnings",
    ]);
    run_step(
        &format!(
            "Checking TAK integration Clippy ({})",
            target.platform.label()
        ),
        &mut integration_clippy,
    )
}

fn check_targets(platform: Platform, for_test: bool) -> Result<Vec<CheckTarget>> {
    let host = host_target()?;
    let platforms = match platform {
        Platform::Host if host.contains("linux") => vec![Platform::Linux],
        Platform::Host if host.contains("windows") => vec![Platform::Windows],
        Platform::Host => bail!("host platform is not configured for quality checks: {host}"),
        Platform::All if host.contains("linux") => {
            vec![Platform::Linux, Platform::Windows, Platform::Android]
        }
        Platform::All if host.contains("windows") => vec![Platform::Windows, Platform::Android],
        Platform::All => vec![Platform::Linux],
        selected => vec![selected],
    };

    platforms
        .into_iter()
        .map(|selected| {
            let triple = match selected {
                Platform::Host => unreachable!(),
                Platform::All => unreachable!(),
                Platform::Linux if host.contains("linux") => host.clone(),
                Platform::Linux => bail!("Linux checks require a Linux host or WSL"),
                Platform::Windows if host.contains("windows") => host.clone(),
                Platform::Windows if host.contains("linux") && command_exists("cargo-xwin") => {
                    WINDOWS_MSVC_TARGET.to_owned()
                }
                Platform::Windows if host.contains("linux") => WINDOWS_GNU_TARGET.to_owned(),
                Platform::Windows => {
                    bail!("Windows cross-checks from this host are not configured")
                }
                Platform::Android => android_target(for_test)?,
            };
            let use_xwin = selected == Platform::Windows
                && host.contains("linux")
                && triple == WINDOWS_MSVC_TARGET;
            Ok(CheckTarget {
                platform: selected,
                triple,
                use_xwin,
            })
        })
        .collect()
}

fn android_target(for_test: bool) -> Result<String> {
    if let Some(target) = env::var_os("FELRAX_ANDROID_TARGET") {
        return Ok(target.to_string_lossy().into_owned());
    }
    if for_test {
        let abi = android_device_abi()?;
        return match abi.as_str() {
            "arm64-v8a" => Ok(ANDROID_ARM64_TARGET.to_owned()),
            "x86_64" => Ok("x86_64-linux-android".to_owned()),
            "x86" => Ok("i686-linux-android".to_owned()),
            "armeabi-v7a" => Ok("armv7-linux-androideabi".to_owned()),
            _ => bail!("unsupported or unavailable Android ABI from adb: {abi:?}"),
        };
    }
    Ok(ANDROID_ARM64_TARGET.to_owned())
}

fn host_target() -> Result<String> {
    let output = Command::new("rustc")
        .args([format!("+{CI_TOOLCHAIN}"), "-vV".to_owned()])
        .output()
        .context("failed to query the pinned Rust host target")?;
    if !output.status.success() {
        bail!("rustc +{CI_TOOLCHAIN} -vV failed");
    }
    String::from_utf8(output.stdout)
        .context("rustc -vV returned invalid UTF-8")?
        .lines()
        .find_map(|line| line.strip_prefix("host: ").map(str::to_owned))
        .context("rustc -vV did not report a host target")
}

fn ensure_target_installed(target: &str) -> Result<()> {
    let output = Command::new("rustup")
        .args(["target", "list", "--installed", "--toolchain", CI_TOOLCHAIN])
        .output()
        .context("failed to query installed Rust targets")?;
    if !output.status.success() {
        bail!("rustup could not list targets for Rust {CI_TOOLCHAIN}");
    }
    let installed = String::from_utf8_lossy(&output.stdout);
    if !installed.lines().any(|line| line == target) {
        bail!(
            "Rust target {target} is not installed for {CI_TOOLCHAIN}; install it with `rustup target add {target} --toolchain {CI_TOOLCHAIN}`"
        );
    }
    Ok(())
}

fn cargo_for_target(workspace: &Path, target: &CheckTarget, run_tests: bool) -> Result<Command> {
    let mut command = cargo(workspace);
    configure_desktop_sdk(&mut command, workspace, &target.triple);
    let target_key = target.triple.replace('-', "_").to_ascii_uppercase();
    if target.use_xwin {
        command.arg("xwin");
        if run_tests {
            command.env(
                format!("CARGO_TARGET_{target_key}_RUNNER"),
                workspace.join("scripts/windows-cargo-test-runner.sh"),
            );
            command.env("WINEDEBUG", "-all");
        }
        return Ok(command);
    }
    match target.platform {
        Platform::Windows if target.triple == WINDOWS_GNU_TARGET => {
            let linker = "x86_64-w64-mingw32-gcc";
            let archiver = "x86_64-w64-mingw32-gcc-ar";
            require_command(linker, "MinGW-w64 Windows linker")?;
            command.env(format!("CARGO_TARGET_{target_key}_LINKER"), linker);
            command.env("CC_x86_64_pc_windows_gnu", linker);
            command.env("AR_x86_64_pc_windows_gnu", archiver);
            if run_tests {
                let wine_runner = workspace.join("scripts/windows-cargo-test-runner.sh");
                command.env(format!("CARGO_TARGET_{target_key}_RUNNER"), wine_runner);
                command.env("WINEDEBUG", "-all");
            }
        }
        Platform::Android => {
            configure_android_target(&mut command, workspace, &target.triple, run_tests)?
        }
        _ => {}
    }
    Ok(command)
}

fn configure_desktop_sdk(command: &mut Command, workspace: &Path, target: &str) {
    if env::var_os("FELRAX_DESKTOP_SDK_DIR").is_some() {
        return;
    }
    let target_root = workspace.join("target/felrax-dist/desktop").join(target);
    for sdk_dir in [target_root.join("full"), target_root] {
        if sdk_dir.join("VERSION").is_file() {
            command.env("FELRAX_DESKTOP_SDK_DIR", sdk_dir);
            return;
        }
    }
}

fn configure_android_target(
    command: &mut Command,
    workspace: &Path,
    target: &str,
    run_tests: bool,
) -> Result<()> {
    let ndk = find_android_ndk()?;
    let host_tag = ndk_host_tag()?;
    let bin = ndk
        .join("toolchains/llvm/prebuilt")
        .join(host_tag)
        .join("bin");
    let prefix = match target {
        "aarch64-linux-android" => "aarch64-linux-android",
        "x86_64-linux-android" => "x86_64-linux-android",
        "i686-linux-android" => "i686-linux-android",
        "armv7-linux-androideabi" => "armv7a-linux-androideabi",
        _ => bail!("unsupported Android Rust target: {target}"),
    };
    let linker = bin.join(format!("{prefix}24-clang"));
    let cxx = bin.join(format!("{prefix}24-clang++"));
    let ar = bin.join("llvm-ar");
    if !linker.is_file() || !ar.is_file() {
        bail!(
            "Android NDK toolchain is incomplete under {}",
            bin.display()
        );
    }
    let target_key = target.replace('-', "_");
    command.env(
        format!("CARGO_TARGET_{}_LINKER", target_key.to_ascii_uppercase()),
        &linker,
    );
    command.env(format!("CC_{target_key}"), &linker);
    command.env(format!("CXX_{target_key}"), &cxx);
    command.env(format!("AR_{target_key}"), &ar);
    if run_tests {
        command.env(
            format!("CARGO_TARGET_{}_RUNNER", target_key.to_ascii_uppercase()),
            workspace.join("scripts/android-cargo-test-runner.sh"),
        );
        ensure_android_device(target)?;
    }
    Ok(())
}

fn find_android_ndk() -> Result<PathBuf> {
    let host_tag = ndk_host_tag()?;
    let mut candidates = Vec::new();
    for name in ["ANDROID_NDK_HOME", "ANDROID_NDK_ROOT"] {
        if let Some(value) = env::var_os(name) {
            candidates.push(PathBuf::from(value));
        }
    }
    for name in ["ANDROID_HOME", "ANDROID_SDK_ROOT"] {
        if let Some(value) = env::var_os(name) {
            candidates.extend(ndk_candidates(Path::new(&value))?);
        }
    }
    if let Some(home) = env::var_os("HOME") {
        candidates.extend(ndk_candidates(&PathBuf::from(home).join("Android/Sdk"))?);
    }
    candidates.retain(|candidate| {
        candidate
            .join("toolchains/llvm/prebuilt")
            .join(host_tag)
            .join("bin/llvm-ar")
            .is_file()
    });
    candidates.sort();
    candidates.dedup();
    candidates
        .pop()
        .context("Android checks need an installed NDK; set ANDROID_NDK_HOME")
}

fn ndk_candidates(sdk: &Path) -> Result<Vec<PathBuf>> {
    let mut candidates = Vec::new();
    let ndk_root = sdk.join("ndk");
    if ndk_root.is_dir() {
        for entry in fs::read_dir(&ndk_root)
            .with_context(|| format!("failed to read {}", ndk_root.display()))?
        {
            let path = entry?.path();
            if path.is_dir() {
                candidates.push(path);
            }
        }
    }
    let bundle = sdk.join("ndk-bundle");
    if bundle.is_dir() {
        candidates.push(bundle);
    }
    Ok(candidates)
}

fn ndk_host_tag() -> Result<&'static str> {
    match (env::consts::OS, env::consts::ARCH) {
        ("linux", "x86_64") => Ok("linux-x86_64"),
        ("macos", "x86_64") => Ok("darwin-x86_64"),
        ("macos", "aarch64") => Ok("darwin-arm64"),
        ("windows", "x86_64") => Ok("windows-x86_64"),
        _ => bail!("Android NDK checks are not configured for this host"),
    }
}

fn ensure_android_device(target: &str) -> Result<()> {
    let abi = android_device_abi()?;
    let compatible = match target {
        "aarch64-linux-android" => abi == "arm64-v8a",
        "x86_64-linux-android" => abi == "x86_64",
        "i686-linux-android" => abi == "x86",
        "armv7-linux-androideabi" => abi == "armeabi-v7a",
        _ => false,
    };
    if !compatible {
        bail!("Android test target {target} does not match connected device ABI {abi:?}");
    }
    Ok(())
}

fn android_device_abi() -> Result<String> {
    let mut adb = Command::new("adb");
    if let Some(serial) = env::var_os("ANDROID_SERIAL") {
        adb.args(["-s"]).arg(serial);
    }
    let output = adb
        .args(["shell", "getprop", "ro.product.cpu.abi"])
        .output()
        .context("Android checks need adb and a connected device or emulator")?;
    if !output.status.success() {
        bail!("adb could not query the connected Android device ABI");
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

fn require_command(command: &str, description: &str) -> Result<()> {
    let status = Command::new(command).arg("--version").output();
    if status.is_err() {
        bail!("{description} is required for this target; install {command}");
    }
    Ok(())
}

fn command_exists(command: &str) -> bool {
    Command::new(command).arg("--version").output().is_ok()
}

fn append_target(command: &mut Command, target: &CheckTarget) {
    command.args(["--target", &target.triple]);
}

fn append_clippy_packages(command: &mut Command, target: &CheckTarget) {
    if target.platform == Platform::Android {
        for package in ANDROID_CLIPPY_PACKAGES {
            command.args(["--package", package]);
        }
    } else {
        for package in WORKSPACE_PACKAGES {
            if target.platform == Platform::Windows && *package == "felrax-android" {
                continue;
            }
            command.args(["--package", package]);
        }
    }
}

fn append_clippy_features(command: &mut Command, target: &CheckTarget) {
    if target.platform != Platform::Android {
        command.arg("--all-features");
    }
}

fn cargo(workspace: &Path) -> Command {
    let mut command = Command::new("cargo");
    command
        .arg(format!("+{CI_TOOLCHAIN}"))
        .current_dir(workspace);
    command
}

fn run_step(label: &str, command: &mut Command) -> Result<()> {
    super::run_step(&format!("{label} (Rust {CI_TOOLCHAIN})"), command)
}

//! Rust formatting, lint, and test commands shared with CI.

use super::run_step;
use anyhow::{Context as _, Result, bail};
use clap::ValueEnum;
use std::{
    collections::HashSet,
    env, fs,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

const WINDOWS_GNU_TARGET: &str = "x86_64-pc-windows-gnu";
const WINDOWS_MSVC_TARGET: &str = "x86_64-pc-windows-msvc";
const ANDROID_ARM64_TARGET: &str = "aarch64-linux-android";
const WASM_TARGET: &str = "wasm32-unknown-unknown";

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

const WASM_PACKAGES: &[&str] = &[
    "felrax-core",
    "felrax-egui",
    "felrax-network-engine",
    "felrax-network-plugin",
    "felrax-wasm-sdk",
];

const WASM_TEST_PACKAGES: &[&str] = &[
    "felrax-core",
    "felrax-egui",
    "felrax-network-engine",
    "felrax-network-plugin",
    "felrax-wasm-sdk",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum Platform {
    Host,
    All,
    Linux,
    Windows,
    Android,
    Wasm,
}

impl Platform {
    fn label(self) -> &'static str {
        match self {
            Self::Host => "host platform",
            Self::All => "all platforms",
            Self::Linux => "Linux",
            Self::Windows => "Windows",
            Self::Android => "Android",
            Self::Wasm => "WebAssembly",
        }
    }
}

#[derive(Clone, Debug)]
struct CheckTarget {
    platform: Platform,
    triple: String,
    use_xwin: bool,
    android_serial: Option<String>,
}

pub fn lint(workspace: &Path, platform: Platform) -> Result<()> {
    let ran_linux_in_wsl = run_linux_in_wsl(workspace, platform, QualityCommand::Lint, false)?;
    if platform == Platform::Linux && ran_linux_in_wsl {
        return Ok(());
    }
    check_format(workspace)?;
    let targets = check_targets(workspace, platform, None)?;
    for target in &targets {
        ensure_target_installed(workspace, &target.triple)?;
        run_strict_clippy(workspace, target)?;
    }
    println!(
        "Formatting and strict Clippy passed for {}.",
        platform.label()
    );
    Ok(())
}

pub fn test(workspace: &Path, platform: Platform) -> Result<()> {
    let ran_linux_in_wsl = run_linux_in_wsl(workspace, platform, QualityCommand::Test, false)?;
    if platform == Platform::Linux && ran_linux_in_wsl {
        return Ok(());
    }
    let android_runtime = if matches!(platform, Platform::Android | Platform::All) {
        Some(AndroidTestRuntime::start(workspace)?)
    } else {
        None
    };
    let android_serial = android_runtime
        .as_ref()
        .map(|runtime| runtime.serial.as_str());
    let targets = check_targets(workspace, platform, android_serial)?;
    for target in &targets {
        ensure_target_installed(workspace, &target.triple)?;
        if target.platform == Platform::Wasm {
            run_wasm_tests(workspace, target)?;
            continue;
        }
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
    let targets = check_targets(workspace, platform, None)?;
    for target in &targets {
        ensure_target_installed(workspace, &target.triple)?;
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
    run_step("Checking Rust formatting", &mut format)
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
    )
}

fn run_strict_clippy(workspace: &Path, target: &CheckTarget) -> Result<()> {
    let mut workspace_clippy = cargo_for_target(workspace, target, false)?;
    workspace_clippy.arg("clippy");
    append_target(&mut workspace_clippy, target);
    append_clippy_packages(&mut workspace_clippy, target);
    append_clippy_features(&mut workspace_clippy, target);
    workspace_clippy.args(["--locked"]);
    if target.platform == Platform::Wasm {
        workspace_clippy.arg("--lib");
    } else {
        workspace_clippy.arg("--all-targets");
    }
    workspace_clippy.args(["--no-deps", "--", "-D", "warnings"]);
    workspace_clippy.env("CARGO_BUILD_WARNINGS", "deny");
    run_step(
        &format!(
            "Checking {} Clippy and compiler warnings",
            target.platform.label()
        ),
        &mut workspace_clippy,
    )
}

fn check_targets(
    workspace: &Path,
    platform: Platform,
    android_serial: Option<&str>,
) -> Result<Vec<CheckTarget>> {
    let host = host_target(workspace)?;
    let platforms = match platform {
        Platform::Host if host.contains("linux") => vec![Platform::Linux],
        Platform::Host if host.contains("windows") => vec![Platform::Windows],
        Platform::Host => bail!("host platform is not configured for quality checks: {host}"),
        Platform::All if host.contains("linux") => {
            vec![
                Platform::Linux,
                Platform::Windows,
                Platform::Android,
                Platform::Wasm,
            ]
        }
        Platform::All if host.contains("windows") => {
            vec![Platform::Windows, Platform::Android, Platform::Wasm]
        }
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
                Platform::Android => android_target(android_serial)?,
                Platform::Wasm => WASM_TARGET.to_owned(),
            };
            let use_xwin = selected == Platform::Windows
                && host.contains("linux")
                && triple == WINDOWS_MSVC_TARGET;
            Ok(CheckTarget {
                platform: selected,
                triple,
                use_xwin,
                android_serial: (selected == Platform::Android)
                    .then(|| android_serial.map(str::to_owned))
                    .flatten(),
            })
        })
        .collect()
}

fn android_target(serial: Option<&str>) -> Result<String> {
    if let Some(target) = env::var_os("FELRAX_ANDROID_TARGET") {
        return Ok(target.to_string_lossy().into_owned());
    }
    if let Some(serial) = serial {
        let abi = android_device_abi(Some(serial))?;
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

fn run_wasm_tests(workspace: &Path, target: &CheckTarget) -> Result<()> {
    let mut rust_tests = cargo(workspace);
    rust_tests.args(["test", "--locked"]);
    for package in WASM_TEST_PACKAGES {
        rust_tests.args(["--package", package]);
    }
    run_step("Running WebAssembly SDK Rust tests", &mut rust_tests)?;

    let mut wasm_check = cargo_for_target(workspace, target, false)?;
    wasm_check.args(["check", "--locked", "--lib"]);
    for package in WASM_PACKAGES {
        wasm_check.args(["--package", package]);
    }
    run_step("Checking WebAssembly library compilation", &mut wasm_check)?;

    let mut javascript_tests = Command::new("npm");
    javascript_tests
        .current_dir(workspace)
        .args(["--prefix", "crates/felrax-wasm-sdk", "test"]);
    run_step(
        "Running WebAssembly SDK JavaScript tests",
        &mut javascript_tests,
    )
}

fn host_target(workspace: &Path) -> Result<String> {
    let output = Command::new("rustc")
        .arg("-vV")
        .current_dir(workspace)
        .output()
        .context("failed to query the Rust host target")?;
    if !output.status.success() {
        bail!("rustc -vV failed");
    }
    String::from_utf8(output.stdout)
        .context("rustc -vV returned invalid UTF-8")?
        .lines()
        .find_map(|line| line.strip_prefix("host: ").map(str::to_owned))
        .context("rustc -vV did not report a host target")
}

fn ensure_target_installed(workspace: &Path, target: &str) -> Result<()> {
    let output = Command::new("rustup")
        .args(["target", "list", "--installed"])
        .current_dir(workspace)
        .output()
        .context("failed to query installed Rust targets")?;
    if !output.status.success() {
        bail!("rustup could not list targets for the active Rust toolchain");
    }
    let installed = String::from_utf8_lossy(&output.stdout);
    if !installed.lines().any(|line| line == target) {
        bail!(
            "Rust target {target} is missing from the active toolchain. Run `rustup target add {target}` in the workspace."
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
        Platform::Android => configure_android_target(
            &mut command,
            workspace,
            &target.triple,
            run_tests,
            target.android_serial.as_deref(),
        )?,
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
    android_serial: Option<&str>,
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
        let serial = android_serial.context("Android test runtime was not selected")?;
        command.env(
            format!("CARGO_TARGET_{}_RUNNER", target_key.to_ascii_uppercase()),
            workspace.join("scripts/android-cargo-test-runner.sh"),
        );
        command.env("ANDROID_SERIAL", serial);
        command.env("ADB", adb_path()?);
        ensure_android_device(target, serial)?;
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

fn ensure_android_device(target: &str, serial: &str) -> Result<()> {
    let abi = android_device_abi(Some(serial))?;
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

fn android_device_abi(serial: Option<&str>) -> Result<String> {
    let mut adb = adb_command()?;
    if let Some(serial) = serial {
        adb.args(["-s", serial]);
    } else if let Some(serial) = env::var_os("ANDROID_SERIAL") {
        adb.args(["-s"]).arg(serial);
    }
    let output = adb
        .args(["shell", "getprop", "ro.product.cpu.abi"])
        .output()
        .context("Could not query the selected Android emulator/device with adb")?;
    if !output.status.success() {
        bail!("adb could not query the selected Android runtime ABI");
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

struct AndroidTestRuntime {
    serial: String,
    adb: PathBuf,
    emulator: Option<Child>,
}

impl AndroidTestRuntime {
    fn start(workspace: &Path) -> Result<Self> {
        let adb = adb_path()?;
        if let Some(serial) = env::var_os("ANDROID_SERIAL") {
            let serial = serial.to_string_lossy().into_owned();
            wait_for_android_boot(&adb, &serial, Duration::from_secs(30), None)?;
            return Ok(Self {
                serial,
                adb,
                emulator: None,
            });
        }

        if let Some(serial) = running_emulator_serials(&adb)?.into_iter().next() {
            wait_for_android_boot(&adb, &serial, Duration::from_secs(180), None)?;
            return Ok(Self {
                serial,
                adb,
                emulator: None,
            });
        }

        let emulator_path = android_sdk_tool("emulator/emulator")
            .filter(|path| path.is_file())
            .or_else(|| command_on_path("emulator"))
            .context("Android tests need the Android SDK Emulator installed")?;
        let avd_output = Command::new(&emulator_path)
            .arg("-list-avds")
            .output()
            .context("Could not list Android emulator AVDs")?;
        if !avd_output.status.success() {
            bail!("Android SDK Emulator could not list AVDs");
        }
        let avds = String::from_utf8_lossy(&avd_output.stdout)
            .lines()
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .map(str::to_owned)
            .collect::<Vec<_>>();
        let avd = select_android_avd(workspace, &avds)?;
        let existing_serials = running_emulator_serials(&adb)?
            .into_iter()
            .collect::<HashSet<_>>();
        println!("Starting Android SDK emulator '{avd}' for Android tests...");
        let mut emulator = Command::new(&emulator_path)
            .args(["-avd", &avd, "-no-window", "-no-audio", "-no-boot-anim"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .context("Could not start Android SDK emulator")?;
        let serial = match wait_for_new_emulator(
            &adb,
            &existing_serials,
            &mut emulator,
            Duration::from_secs(180),
        ) {
            Ok(serial) => serial,
            Err(error) => {
                let _ = emulator.kill();
                let _ = emulator.wait();
                return Err(error);
            }
        };
        Ok(Self {
            serial,
            adb,
            emulator: Some(emulator),
        })
    }
}

impl Drop for AndroidTestRuntime {
    fn drop(&mut self) {
        let Some(mut emulator) = self.emulator.take() else {
            return;
        };
        let stopped = Command::new(&self.adb)
            .args(["-s", &self.serial, "emu", "kill"])
            .status()
            .is_ok_and(|status| status.success());
        for _ in 0..20 {
            if emulator.try_wait().ok().flatten().is_some() {
                return;
            }
            thread::sleep(Duration::from_millis(100));
        }
        if !stopped || emulator.try_wait().ok().flatten().is_none() {
            let _ = emulator.kill();
        }
        let _ = emulator.wait();
    }
}

fn adb_path() -> Result<PathBuf> {
    if let Some(path) = env::var_os("ADB") {
        return Ok(PathBuf::from(path));
    }
    if let Some(path) = command_on_path("adb") {
        return Ok(path);
    }
    android_sdk_tool("platform-tools/adb")
        .filter(|path| path.is_file())
        .context("Android tests need Android SDK platform-tools (adb)")
}

fn adb_command() -> Result<Command> {
    Ok(Command::new(adb_path()?))
}

fn android_sdk_tool(tool: &str) -> Option<PathBuf> {
    let mut roots = Vec::new();
    for name in ["ANDROID_HOME", "ANDROID_SDK_ROOT"] {
        if let Some(root) = env::var_os(name) {
            roots.push(PathBuf::from(root));
        }
    }
    if let Some(home) = env::var_os("HOME") {
        roots.push(PathBuf::from(home).join("Android/Sdk"));
    }
    roots
        .into_iter()
        .map(|root| root.join(tool))
        .find(|path| path.is_file())
}

fn command_on_path(program: &str) -> Option<PathBuf> {
    let path = env::var_os("PATH")?;
    env::split_paths(&path)
        .map(|dir| dir.join(program))
        .find(|candidate| candidate.is_file())
}

fn running_emulator_serials(adb: &Path) -> Result<Vec<String>> {
    let output = Command::new(adb)
        .arg("devices")
        .output()
        .context("Could not query Android devices with adb")?;
    if !output.status.success() {
        bail!("adb devices failed while selecting an Android emulator");
    }
    Ok(String::from_utf8_lossy(&output.stdout)
        .lines()
        .skip(1)
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            let serial = fields.next()?;
            let state = fields.next()?;
            (serial.starts_with("emulator-") && state == "device").then(|| serial.to_owned())
        })
        .collect())
}

fn wait_for_new_emulator(
    adb: &Path,
    existing: &HashSet<String>,
    emulator: &mut Child,
    timeout: Duration,
) -> Result<String> {
    let deadline = Instant::now() + timeout;
    let mut serial = None;
    loop {
        if let Some(status) = emulator
            .try_wait()
            .context("Could not check Android emulator process")?
        {
            bail!("Android SDK emulator exited during startup ({status})");
        }
        if serial.is_none() {
            serial = running_emulator_serials(adb)?
                .into_iter()
                .find(|candidate| !existing.contains(candidate));
        }
        if let Some(serial) = serial.as_ref()
            && android_boot_completed(adb, serial)
        {
            return Ok(serial.clone());
        }
        if Instant::now() >= deadline {
            bail!("Android SDK emulator did not finish booting within 180 seconds");
        }
        thread::sleep(Duration::from_secs(1));
    }
}

fn wait_for_android_boot(
    adb: &Path,
    serial: &str,
    timeout: Duration,
    _: Option<&mut Child>,
) -> Result<()> {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if android_boot_completed(adb, serial) {
            return Ok(());
        }
        thread::sleep(Duration::from_secs(1));
    }
    bail!("Android runtime {serial} did not finish booting within the allotted time")
}

fn android_boot_completed(adb: &Path, serial: &str) -> bool {
    Command::new(adb)
        .args(["-s", serial, "shell", "getprop", "sys.boot_completed"])
        .output()
        .is_ok_and(|output| output.status.success() && output.stdout.trim_ascii() == b"1")
}

fn select_android_avd(workspace: &Path, names: &[String]) -> Result<String> {
    if names.is_empty() {
        bail!(
            "No Android AVD is installed. Create one in Android Studio Device Manager, or set ANDROID_SERIAL to explicitly select a connected device."
        );
    }
    let avd_root = env::var_os("ANDROID_AVD_HOME")
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".android/avd")))
        .context("Could not locate Android AVD configuration directory")?;
    let installed = installed_android_targets(workspace)?;
    let requested = env::var("FELRAX_ANDROID_TARGET").ok();
    let mut candidates = names
        .iter()
        .filter_map(|name| {
            let config =
                fs::read_to_string(avd_root.join(format!("{name}.avd/config.ini"))).ok()?;
            let abi = config
                .lines()
                .find_map(|line| line.strip_prefix("abi.type="))
                .or_else(|| {
                    config
                        .lines()
                        .find_map(|line| line.strip_prefix("image.sysdir.1="))
                        .and_then(|path| path.trim_end_matches('/').rsplit('/').next())
                })?;
            let target = android_target_for_abi(abi)?;
            if !installed.contains(target)
                || requested.as_deref().is_some_and(|value| value != target)
            {
                return None;
            }
            let api = config
                .lines()
                .find_map(|line| line.strip_prefix("image.sysdir.1="))
                .and_then(|path| {
                    path.split('/')
                        .find_map(|part| part.strip_prefix("android-")?.parse::<u32>().ok())
                })
                .unwrap_or_default();
            Some((api, name.clone()))
        })
        .collect::<Vec<_>>();
    candidates.sort_by_key(|(api, _)| std::cmp::Reverse(*api));
    candidates
        .into_iter()
        .next()
        .map(|(_, name)| name)
        .context("No installed Android AVD matches a Rust Android target. Install the matching Rust target or configure FELRAX_ANDROID_TARGET.")
}

fn installed_android_targets(workspace: &Path) -> Result<HashSet<String>> {
    let output = Command::new("rustup")
        .args(["target", "list", "--installed"])
        .current_dir(workspace)
        .output()
        .context("Could not query installed Android Rust targets")?;
    if !output.status.success() {
        bail!("rustup could not list targets for the active Rust toolchain");
    }
    Ok(String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(str::to_owned)
        .collect())
}

fn android_target_for_abi(abi: &str) -> Option<&'static str> {
    match abi {
        "arm64-v8a" => Some(ANDROID_ARM64_TARGET),
        "x86_64" => Some("x86_64-linux-android"),
        "x86" => Some("i686-linux-android"),
        "armeabi-v7a" => Some("armv7-linux-androideabi"),
        _ => None,
    }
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
    if target.platform == Platform::Wasm {
        for package in WASM_PACKAGES {
            command.args(["--package", package]);
        }
    } else if target.platform == Platform::Android {
        for package in ANDROID_CLIPPY_PACKAGES {
            command.args(["--package", package]);
        }
    } else {
        for package in WORKSPACE_PACKAGES {
            if matches!(target.platform, Platform::Linux | Platform::Windows)
                && matches!(*package, "felrax-android" | "felrax-wasm-sdk")
            {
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
    command.current_dir(workspace);
    command
}

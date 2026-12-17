use super::ANDROID_ARM64_TARGET;
use anyhow::{Context as _, Result, bail};
use std::{
    collections::HashSet,
    env, fs,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};
pub(super) fn find_android_ndk() -> Result<PathBuf> {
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

pub(super) fn ndk_host_tag() -> Result<&'static str> {
    match (env::consts::OS, env::consts::ARCH) {
        ("linux", "x86_64") => Ok("linux-x86_64"),
        ("macos", "x86_64") => Ok("darwin-x86_64"),
        ("macos", "aarch64") => Ok("darwin-arm64"),
        ("windows", "x86_64") => Ok("windows-x86_64"),
        _ => bail!("Android NDK checks are not configured for this host"),
    }
}

pub(super) fn ensure_android_device(target: &str, serial: &str) -> Result<()> {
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

pub(super) fn android_device_abi(serial: Option<&str>) -> Result<String> {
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

pub(super) struct AndroidTestRuntime {
    pub(super) serial: String,
    adb: PathBuf,
    emulator: Option<Child>,
}

impl AndroidTestRuntime {
    pub(super) fn start(workspace: &Path) -> Result<Self> {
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

pub(super) fn adb_path() -> Result<PathBuf> {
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

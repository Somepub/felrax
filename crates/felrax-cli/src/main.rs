use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Command, ExitStatus},
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context as _, Result, bail};
use sysinfo::{Pid, System};

fn main() -> Result<()> {
    let args = env::args().skip(1).collect::<Vec<_>>();
    if matches!(args.as_slice(), [command] if matches!(command.as_str(), "help" | "--help" | "-h"))
    {
        print_usage();
        return Ok(());
    }
    if matches!(args.as_slice(), [command] if matches!(command.as_str(), "version" | "--version" | "-V"))
    {
        println!("felrax {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    let workspace = find_workspace()?;
    match args.as_slice() {
        [command] if command == "start" => start_desktop(&workspace),
        [command] if command == "restart" => restart_desktop(&workspace),
        [command] if command == "start-android" => start_android(&workspace),
        [build, target, options @ ..] if build == "build" && target == "wasm" => {
            build_wasm(&workspace, options)
        }
        [plugin, command] if plugin == "plugin" && command == "dev" => {
            plugin_dev(&workspace, "network")
        }
        [plugin, command, id] if plugin == "plugin" && command == "dev" => {
            plugin_dev(&workspace, id)
        }
        [plugin, command] if plugin == "plugin" && command == "android-dev" => {
            plugin_android_dev(&workspace, "network")
        }
        [plugin, command, id] if plugin == "plugin" && command == "android-dev" => {
            plugin_android_dev(&workspace, id)
        }
        _ => {
            print_usage();
            bail!("unknown or incomplete command")
        }
    }
}

fn print_usage() {
    eprintln!(
        "Felrax developer commands:\n  felrax start\n  felrax restart\n  felrax start-android\n  felrax build wasm [--fast|--dev] [--opt]\n  felrax plugin dev [network]\n  felrax plugin android-dev [network]"
    );
}

fn find_workspace() -> Result<PathBuf> {
    if let Some(path) = env::var_os("FELRAX_WORKSPACE") {
        let workspace = validate_workspace(PathBuf::from(path))?;
        remember_workspace(&workspace);
        return Ok(workspace);
    }

    let path = env::current_dir().context("failed to read the current directory")?;
    if let Some(workspace) = find_workspace_ancestor(path) {
        remember_workspace(&workspace);
        return Ok(workspace);
    }

    if let Some(saved) = saved_workspace()? {
        return validate_workspace(saved).context(
            "the saved Felrax workspace is no longer valid; run `felrax start` inside the checkout or set FELRAX_WORKSPACE",
        );
    }

    bail!("run this command inside a Felrax checkout once or set FELRAX_WORKSPACE")
}

fn find_workspace_ancestor(mut path: PathBuf) -> Option<PathBuf> {
    loop {
        if is_workspace(&path) {
            return Some(path);
        }
        if !path.pop() {
            return None;
        }
    }
}

fn validate_workspace(path: PathBuf) -> Result<PathBuf> {
    let path = path
        .canonicalize()
        .with_context(|| format!("invalid FELRAX_WORKSPACE: {}", path.display()))?;
    if !is_workspace(&path) {
        bail!("{} is not a Felrax workspace", path.display());
    }
    Ok(path)
}

fn is_workspace(path: &Path) -> bool {
    path.join("Cargo.toml").is_file()
        && path.join("desktop").is_dir()
        && path.join("android").is_dir()
}

fn workspace_record_path() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .map(|root| root.join("Felrax").join("dev-workspace"))
    }

    #[cfg(not(windows))]
    {
        env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
            .map(|root| root.join("felrax").join("dev-workspace"))
    }
}

fn saved_workspace() -> Result<Option<PathBuf>> {
    let Some(record) = workspace_record_path() else {
        return Ok(None);
    };
    if !record.is_file() {
        return Ok(None);
    }

    let value = fs::read_to_string(&record)
        .with_context(|| format!("failed to read saved workspace from {}", record.display()))?;
    let value = value.trim();
    Ok((!value.is_empty()).then(|| PathBuf::from(value)))
}

fn remember_workspace(workspace: &Path) {
    let Some(record) = workspace_record_path() else {
        return;
    };
    let result = (|| -> Result<()> {
        if fs::read_to_string(&record).is_ok_and(|saved| Path::new(saved.trim()) == workspace) {
            return Ok(());
        }
        if let Some(parent) = record.parent() {
            fs::create_dir_all(parent)
                .with_context(|| format!("failed to create {}", parent.display()))?;
        }
        fs::write(&record, workspace.to_string_lossy().as_bytes())
            .with_context(|| format!("failed to save workspace to {}", record.display()))
    })();
    if let Err(error) = result {
        eprintln!("Warning: could not remember the Felrax workspace: {error:#}");
    }
}

fn start_desktop(workspace: &Path) -> Result<()> {
    let running = desktop_processes(workspace);
    if !running.is_empty() {
        println!(
            "Felrax Desktop is already running (PID {}). Use `felrax restart` to rebuild and restart it.",
            display_pids(&running)
        );
        return Ok(());
    }

    run_desktop(workspace)
}

fn restart_desktop(workspace: &Path) -> Result<()> {
    stop_workspace_instances(workspace)?;
    run_desktop(workspace)
}

fn run_desktop(workspace: &Path) -> Result<()> {
    run_checked(
        Command::new("cargo")
            .args(["run", "-p", "felrax-desktop"])
            .env("FELRAX_WORKSPACE", workspace)
            .current_dir(workspace),
    )
}

fn build_wasm(workspace: &Path, options: &[String]) -> Result<()> {
    let script = workspace.join("crates/felrax-wasm-sdk/build-wasm.sh");
    if !script.is_file() {
        bail!("WASM build script not found at {}", script.display());
    }

    #[cfg(windows)]
    let mut command = {
        let mut command = Command::new(windows_bash()?);
        command.arg(&script);
        command
    };

    #[cfg(not(windows))]
    let mut command = Command::new(&script);

    command.args(options).current_dir(workspace);
    run_step("Building Felrax WASM", &mut command)
        .with_context(|| format!("WASM build script failed: {}", script.display()))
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

fn desktop_processes(workspace: &Path) -> Vec<Pid> {
    let executable = workspace
        .join("target/debug")
        .join(format!("felrax-desktop{}", env::consts::EXE_SUFFIX));
    processes_for_executables([executable])
}

fn plugin_processes(workspace: &Path) -> Vec<Pid> {
    let root = workspace.join("desktop/.dev/plugins");
    let executables = fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| fs::read_dir(entry.path()).ok())
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| is_executable(path))
        .collect::<Vec<_>>();
    processes_for_executables(executables)
}

fn processes_for_executables(executables: impl IntoIterator<Item = PathBuf>) -> Vec<Pid> {
    let expected = executables
        .into_iter()
        .map(|path| comparable_path(&path))
        .collect::<std::collections::HashSet<_>>();
    let system = System::new_all();

    system
        .processes()
        .iter()
        .filter_map(|(pid, process)| {
            process
                .exe()
                .filter(|path| expected.contains(&comparable_path(path)))
                .map(|_| *pid)
        })
        .collect()
}

fn is_executable(path: &Path) -> bool {
    if !path.is_file() {
        return false;
    }
    if cfg!(target_os = "windows") {
        path.extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("exe"))
    } else {
        path.extension().is_none()
    }
}

fn comparable_path(path: &Path) -> String {
    let path = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let value = path.to_string_lossy().replace('\\', "/");
    if cfg!(target_os = "windows") {
        value.to_lowercase()
    } else {
        value
    }
}

fn display_pids(pids: &[Pid]) -> String {
    pids.iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(", ")
}

fn stop_processes(pids: &[Pid]) -> Result<()> {
    let system = System::new_all();
    for pid in pids {
        let Some(process) = system.process(*pid) else {
            continue;
        };
        if !process.kill() {
            bail!("failed to stop Felrax Desktop process {pid}");
        }
    }
    Ok(())
}

fn stop_workspace_instances(workspace: &Path) -> Result<()> {
    let desktop = desktop_processes(workspace);
    let plugins = plugin_processes(workspace);
    let mut running = desktop;
    running.extend(plugins);
    running.sort_unstable();
    running.dedup();
    if running.is_empty() {
        return Ok(());
    }

    println!(
        "Stopping the running Felrax development instance (PID {})...",
        display_pids(&running)
    );
    stop_processes(&running)?;

    let started = Instant::now();
    while !desktop_processes(workspace).is_empty() || !plugin_processes(workspace).is_empty() {
        if started.elapsed() >= Duration::from_secs(5) {
            bail!("Felrax development processes did not stop within 5 seconds");
        }
        thread::sleep(Duration::from_millis(100));
    }
    Ok(())
}

fn stop_plugin_instances(workspace: &Path) -> Result<()> {
    let running = plugin_processes(workspace);
    if running.is_empty() {
        return Ok(());
    }
    println!("Stopping the previous development plugin...");
    stop_processes(&running)?;
    let started = Instant::now();
    while !plugin_processes(workspace).is_empty() {
        if started.elapsed() >= Duration::from_secs(5) {
            bail!("development plugin did not stop within 5 seconds");
        }
        thread::sleep(Duration::from_millis(100));
    }
    Ok(())
}

fn start_android(workspace: &Path) -> Result<()> {
    let android = workspace.join("android");
    run_step(
        "Building and installing Felrax Android",
        gradle(&android).arg(":app:installDebug"),
    )?;
    adb_best_effort(workspace, &["shell", "input", "keyevent", "KEYCODE_WAKEUP"]);
    adb_best_effort(workspace, &["shell", "wm", "dismiss-keyguard"]);
    run_step(
        "Starting Felrax Android",
        Command::new("adb")
            .args([
                "shell",
                "am",
                "start",
                "-W",
                "-n",
                "ee.felrax.android/.FelraxRestartActivity",
            ])
            .current_dir(workspace),
    )?;
    wait_for_android_ui(workspace)?;
    follow_android_logs(false)
}

fn adb_best_effort(workspace: &Path, args: &[&str]) {
    let result = Command::new("adb")
        .args(args)
        .current_dir(workspace)
        .output();
    if let Ok(output) = result {
        if !output.status.success() {
            let detail = String::from_utf8_lossy(&output.stderr);
            eprintln!("Android device command was skipped: {}", detail.trim());
        }
    }
}

fn wait_for_android_ui(workspace: &Path) -> Result<()> {
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(15) {
        let output = Command::new("adb")
            .args(["shell", "dumpsys", "activity", "activities"])
            .current_dir(workspace)
            .output()
            .context("failed to inspect Felrax Android startup")?;
        if output.status.success() {
            let state = String::from_utf8_lossy(&output.stdout);
            if state.lines().any(|line| {
                line.contains("ResumedActivity")
                    && line.contains("ee.felrax.android/.FelraxActivity")
            }) {
                let window = Command::new("adb")
                    .args(["shell", "dumpsys", "window"])
                    .current_dir(workspace)
                    .output()
                    .context("failed to inspect the Android lock screen")?;
                if String::from_utf8_lossy(&window.stdout).contains("isKeyguardShowing=true") {
                    println!("Felrax Android launched; unlock the device to show its UI");
                } else {
                    println!("Felrax Android UI is ready");
                }
                return Ok(());
            }
        }
        thread::sleep(Duration::from_millis(200));
    }
    bail!(
        "Felrax Android did not reach its UI within 15 seconds; unlock the device and inspect `adb logcat -s felrax_launcher FelraxActivity felrax-app AndroidRuntime`"
    )
}

fn plugin_dev(workspace: &Path, id: &str) -> Result<()> {
    if id != "network" {
        bail!("unknown workspace desktop plugin '{id}'");
    }
    if desktop_processes(workspace).is_empty() {
        bail!(
            "Felrax Desktop is not running; start it in another terminal with `felrax start`, then run this command again"
        );
    }
    run_step(
        "Building the desktop Plugin SDK",
        Command::new("cargo")
            .args(["build", "-p", "felrax-desktop-sdk"])
            .current_dir(workspace),
    )?;
    run_step(
        "Building the network development plugin",
        Command::new("cargo")
            .args(["build", "-p", "felrax-desktop-network-plugin"])
            .current_dir(workspace),
    )?;

    stop_plugin_instances(workspace)?;

    let source = workspace.join("desktop/plugins/felrax-desktop-network-plugin");
    let target = workspace.join("desktop/.dev/plugins/network");
    let debug = workspace.join("target/debug");
    fs::create_dir_all(&target)
        .with_context(|| format!("failed to create {}", target.display()))?;
    copy(&source.join("meta.json"), &target.join("meta.json"))?;

    #[cfg(target_os = "windows")]
    {
        copy(
            &debug.join("felrax-desktop-network-plugin.exe"),
            &target.join("felrax-desktop-network-plugin.exe"),
        )?;
        copy(
            &debug.join("felrax_desktop_sdk.dll"),
            &target.join("felrax_desktop_sdk.dll"),
        )?;
    }
    #[cfg(target_os = "linux")]
    {
        copy(
            &debug.join("felrax-desktop-network-plugin"),
            &target.join("felrax-desktop-network-plugin"),
        )?;
        copy(
            &debug.join("libfelrax_desktop_sdk.so"),
            &target.join("libfelrax_desktop_sdk.so"),
        )?;
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    bail!("desktop plugin development is not configured for this platform");

    let executable = target.join(format!(
        "felrax-desktop-network-plugin{}",
        env::consts::EXE_SUFFIX
    ));
    println!("Development plugin started; press Ctrl+C to stop it.");
    let mut command = Command::new(executable);

    command
        .env("FELRAX_PLUGIN_ID", id)
        .env("FELRAX_PLUGIN_TOKEN", format!("felrax-development-v1:{id}"))
        .current_dir(&target);

    #[cfg(target_os = "linux")]
    {
        let existing = env::var_os("LD_LIBRARY_PATH").unwrap_or_default();

        let mut paths = vec![target.clone()];
        paths.extend(env::split_paths(&existing));

        command.env(
            "LD_LIBRARY_PATH",
            env::join_paths(paths).context("failed to build LD_LIBRARY_PATH")?,
        );
    }

    run_checked(&mut command)
}

fn plugin_android_dev(workspace: &Path, id: &str) -> Result<()> {
    if id != "network" {
        bail!("unknown workspace Android plugin '{id}'");
    }
    let plugin = workspace.join("android/plugins/felrax-android-network-plugin");
    run_step(
        "Building and installing the Android network plugin",
        gradle(&plugin).arg(":app:installDebug"),
    )?;
    println!(
        "Android development plugin installed successfully. It will be enabled automatically by a running Felrax debug app."
    );
    follow_android_logs(true)
}

fn follow_android_logs(plugin_only: bool) -> Result<()> {
    println!("Following Felrax Android logs; press Ctrl+C to stop.");
    let mut command = Command::new("adb");
    command.args(["logcat", "-v", "color"]);
    if plugin_only {
        command.args(["felrax-plugin-network:V", "felrax-sdk:V", "*:S"]);
    } else {
        command.args([
            "felrax-app:V",
            "felrax_core:V",
            "felrax_egui:V",
            "felrax_android:V",
            "felrax_app:V",
            "felrax_launcher:V",
            "FelraxActivity:V",
            "ee.felrax.android:V",
            "felrax_service:V",
            "felrax-camera:V",
            "felrax-cam:V",
            "felrax-camperm:V",
            "felrax-hwdec:V",
            "felrax_task_watch:V",
            "*:S",
        ]);
    }
    run_checked(&mut command)
}

fn gradle(directory: &Path) -> Command {
    #[cfg(target_os = "windows")]
    let executable = directory.join("gradlew.bat");

    #[cfg(not(target_os = "windows"))]
    let executable = {
        use std::os::unix::fs::PermissionsExt;

        let executable = directory.join("gradlew");

        if let Ok(metadata) = fs::metadata(&executable) {
            let mut permissions = metadata.permissions();

            let mode = permissions.mode();

            if mode & 0o111 == 0 {
                permissions.set_mode(mode | 0o755);

                fs::set_permissions(&executable, permissions)
                    .expect("failed to make gradlew executable");
            }
        }

        executable
    };

    let mut command = Command::new(executable);
    command.current_dir(directory);
    command
}

fn copy(source: &Path, target: &Path) -> Result<()> {
    fs::copy(source, target).with_context(|| {
        format!(
            "failed to copy {} to {}; stop a running plugin if Windows has locked the file",
            source.display(),
            target.display()
        )
    })?;
    Ok(())
}

fn run_checked(command: &mut Command) -> Result<()> {
    let display = format!("{command:?}");
    let status: ExitStatus = command
        .status()
        .with_context(|| format!("failed to start {display}"))?;
    if !status.success() {
        bail!("{display} exited with {status}");
    }
    Ok(())
}

fn run_step(label: &str, command: &mut Command) -> Result<()> {
    println!("{label}...");
    run_checked(command).with_context(|| format!("{label} failed"))?;
    println!("{label}: successful");
    Ok(())
}

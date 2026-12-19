use super::build::build_wasm;
use super::{configure_development_environment, gradle, run_checked, run_step};
use anyhow::{Context as _, Result, bail};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};
use sysinfo::{Pid, System};

pub(super) fn start_server(workspace: &Path, options: &[String]) -> Result<()> {
    let mut command = Command::new("cargo");
    command
        .current_dir(workspace)
        .arg("run")
        .arg("-p")
        .arg("felrax-server")
        .arg("--")
        .args(options);
    run_checked(&mut command)
}

pub(super) fn find_workspace() -> Result<PathBuf> {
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
            "the saved Felrax workspace is no longer valid; run `felrax-cli start` inside the checkout or set FELRAX_WORKSPACE",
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

pub(super) fn start_desktop(workspace: &Path) -> Result<()> {
    let running = native_desktop_processes(workspace);
    if !running.is_empty() {
        println!(
            "Felrax Desktop is already running (PID {}). Close it before running `felrax-cli start` again.",
            display_pids(&running)
        );
        return Ok(());
    }

    run_desktop(workspace)
}

fn run_desktop(workspace: &Path) -> Result<()> {
    let mut build = Command::new("cargo");
    build
        .args(["build", "-p", "felrax-desktop"])
        .current_dir(workspace);
    configure_development_environment(&mut build);
    run_step("Building Felrax Desktop", &mut build)?;

    let interrupted = Arc::new(AtomicBool::new(false));
    let signal_interrupted = interrupted.clone();
    ctrlc::set_handler(move || signal_interrupted.store(true, Ordering::Release))
        .context("failed to install the CLI shutdown handler")?;

    let executable = native_desktop_executable(workspace);
    if !executable.is_file() {
        bail!(
            "Felrax Desktop build produced no executable at {}",
            executable.display()
        );
    }

    let mut command = Command::new(executable);
    command
        .env("FELRAX_WORKSPACE", workspace)
        .current_dir(workspace);
    configure_development_environment(&mut command);
    let display = format!("{command:?}");
    let mut child = command
        .spawn()
        .with_context(|| format!("failed to start {display}"))?;

    loop {
        if interrupted.load(Ordering::Acquire) {
            let shutdown_deadline = Instant::now() + Duration::from_secs(3);
            while Instant::now() < shutdown_deadline {
                if child.try_wait()?.is_some() {
                    return Ok(());
                }
                thread::sleep(Duration::from_millis(50));
            }

            let _ = child.kill();
            let _ = child.wait();
            return Ok(());
        }

        if let Some(status) = child.try_wait()? {
            if !status.success() {
                bail!("{display} exited with {status}");
            }
            return Ok(());
        }

        thread::sleep(Duration::from_millis(100));
    }
}

pub(super) fn start_web(workspace: &Path) -> Result<()> {
    let project = workspace.join("web/felrax-web");
    if !project.join("package.json").is_file() {
        bail!("Felrax browser app was not found at {}", project.display());
    }

    build_wasm(workspace, &["--fast".to_owned(), "--standalone".to_owned()])?;

    if !project.join("node_modules/.modules.yaml").is_file() {
        run_step(
            "Installing Felrax Web dependencies",
            pnpm_command(&["install", "--frozen-lockfile"]).current_dir(&project),
        )?;
    }

    println!("Starting Felrax Web dev server; press Ctrl+C to stop.");
    let mut command = pnpm_command(&["dev", "--host", "0.0.0.0", "--port", "7090"]);
    command
        .env("FELRAX_WORKSPACE", workspace)
        .current_dir(project);
    configure_development_environment(&mut command);
    run_checked(&mut command).context("Felrax Web dev server stopped")
}

fn pnpm_command(args: &[&str]) -> Command {
    #[cfg(windows)]
    let mut command = Command::new("pnpm.cmd");

    #[cfg(unix)]
    let mut command = {
        // Some pnpm wrappers lack a shebang, so spawning them directly returns ENOEXEC.
        if let Some(pnpm_path) = find_on_path("pnpm").filter(|path| is_shebangless_script(path)) {
            let mut command = Command::new("sh");
            command.arg(pnpm_path);
            command
        } else {
            Command::new("pnpm")
        }
    };

    #[cfg(not(any(windows, unix)))]
    let mut command = Command::new("pnpm");

    command.args(args);
    command
}

#[cfg(unix)]
fn find_on_path(program: &str) -> Option<PathBuf> {
    let current_dir = env::current_dir().ok()?;
    env::split_paths(&env::var_os("PATH")?)
        .map(|directory| {
            let candidate = directory.join(program);
            if candidate.is_absolute() {
                candidate
            } else {
                current_dir.join(candidate)
            }
        })
        .find(|candidate| candidate.is_file())
}

#[cfg(unix)]
fn is_shebangless_script(path: &Path) -> bool {
    let Ok(mut file) = fs::File::open(path) else {
        return false;
    };
    let mut prefix = [0; 2];
    std::io::Read::read_exact(&mut file, &mut prefix).is_ok()
        && prefix[0] == b'#'
        && prefix[1] != b'!'
}

fn native_desktop_processes(workspace: &Path) -> Vec<Pid> {
    processes_for_executables([native_desktop_executable(workspace)])
}

fn native_desktop_executable(workspace: &Path) -> PathBuf {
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
    target_dir
        .join("debug")
        .join(format!("felrax-desktop{}", env::consts::EXE_SUFFIX))
}

fn processes_for_executables(executables: impl IntoIterator<Item = PathBuf>) -> Vec<Pid> {
    let expected = executables
        .into_iter()
        .map(|path| comparable_path(&path))
        .collect::<std::collections::HashSet<_>>();
    let Ok(system) = System::new_all() else {
        return Vec::new();
    };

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

pub(super) fn start_android(workspace: &Path) -> Result<()> {
    let android = workspace.join("android");
    let mut command = gradle(&android)?;
    command.arg(":app:installDebug");
    run_step("Building and installing Felrax Android", &mut command)?;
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
                "app.felrax/.FelraxLauncherActivity",
            ])
            .current_dir(workspace),
    )?;
    wait_for_android_ui(workspace)?;
    follow_android_logs()
}

fn adb_best_effort(workspace: &Path, args: &[&str]) {
    let result = Command::new("adb")
        .args(args)
        .current_dir(workspace)
        .output();
    if let Ok(output) = result
        && !output.status.success()
    {
        let detail = String::from_utf8_lossy(&output.stderr);
        eprintln!("Android device command was skipped: {}", detail.trim());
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
                line.contains("ResumedActivity") && line.contains("app.felrax/.FelraxActivity")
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

fn follow_android_logs() -> Result<()> {
    println!("Following Felrax Android logs; press Ctrl+C to stop.");
    let mut command = Command::new("adb");
    command.args(["logcat", "-v", "color"]);
    command.args([
        "felrax-app:V",
        "felrax_core:V",
        "felrax_egui:V",
        "felrax_android:V",
        "felrax_app:V",
        "felrax_launcher:V",
        "FelraxActivity:V",
        "app.felrax:V",
        "felrax_service:V",
        "felrax-camera:V",
        "felrax-cam:V",
        "felrax-camperm:V",
        "felrax-hwdec:V",
        "felrax_task_watch:V",
        "felrax-plugin-network:V",
        "felrax-sdk:V",
        "felrax-transport:V",
        "*:S",
    ]);
    run_checked(&mut command)
}

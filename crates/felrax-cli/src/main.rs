mod versioning;

use anyhow::{Context as _, Result, bail};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Command, ExitStatus},
    thread,
    time::{Duration, Instant},
};
use sysinfo::{Pid, System};

fn main() -> Result<()> {
    let args = env::args().skip(1).collect::<Vec<_>>();
    if matches!(args.as_slice(), [command] if matches!(command.as_str(), "help" | "--help" | "-h"))
    {
        print_usage();
        return Ok(());
    }
    if matches!(args.as_slice(), [command] if matches!(command.as_str(), "--version" | "-V")) {
        println!("felrax {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    let workspace = find_workspace()?;
    match args.as_slice() {
        [command] if command == "start" => start_desktop(&workspace),
        [command, options @ ..] if command == "start" => start_selected(&workspace, options),
        [command] if command == "restart" => restart_desktop(&workspace),
        [command, options @ ..] if command == "test" => run_test(&workspace, options),
        [command, options @ ..] if command == "version" => {
            versioning::run_version_command(&workspace, options)
        }
        [command, options @ ..] if command == "release" => {
            versioning::run_release_command(&workspace, options)
        }
        [build, target, options @ ..] if build == "build" && target == "wasm" => {
            build_wasm(&workspace, options)
        }
        [build, target, options @ ..] if build == "build" && target == "npm" => {
            build_npm(&workspace, options)
        }
        [build, target, options @ ..]
            if build == "build" && matches!(target.as_str(), "android" | "--android") =>
        {
            build_android(&workspace, options)
        }
        [build, target, options @ ..]
            if build == "build" && matches!(target.as_str(), "desktop" | "--desktop") =>
        {
            build_desktop(&workspace, options)
        }
        [plugin, options @ ..] if plugin == "plugin" => start_plugin(&workspace, options),
        _ => {
            print_usage();
            bail!("unknown or incomplete command")
        }
    }
}

fn print_usage() {
    eprintln!(
        "Felrax developer commands:\n  felrax start\n  felrax start --webview\n  felrax start --native-webview\n  felrax start --android\n  felrax start --android --webview\n  felrax start --android --native-webview\n  felrax restart\n  felrax test --sandbox [--android|--desktop] [--stream-burst|--history|--cache] [--visual-objects low|medium|high] [--end-to-end]\n  felrax build wasm [--fast|--dev] [--opt]\n  felrax build npm [--fast|--dev] [--opt]\n  felrax build android [--debug|--release] [--plugin|--full|--webview|--all]\n  felrax build desktop [--debug|--release] [--plugin|--full] [--webview] [--target <triple>]\n  felrax version [show|check]\n  felrax version set <version> [--dry-run]\n  felrax release [prepare] <version> [--dry-run]\n  felrax plugin [network] [--desktop|--webview|--android]"
    );
}

fn run_test(workspace: &Path, options: &[String]) -> Result<()> {
    if options.iter().any(|option| option == "--headless") {
        return run_headless_test(options);
    }
    let mut android = false;
    let mut desktop = false;
    let mut requested_end_to_end = false;
    let mut mode = None::<&str>;
    let mut objects = "medium".to_owned();
    let mut sandbox = false;
    let mut index = 0;
    while index < options.len() {
        match options[index].as_str() {
            "--sandbox" => sandbox = true,
            "--android" => android = true,
            "--desktop" => desktop = true,
            "--end-to-end" => requested_end_to_end = true,
            "--stream-burst" => mode = Some("stream-burst"),
            "--history" => mode = Some("history"),
            "--cache" => mode = Some("cache"),
            "--visual-objects" => {
                index += 1;
                objects = options
                    .get(index)
                    .context("--visual-objects requires low, medium, or high")?
                    .to_ascii_lowercase();
                if !matches!(objects.as_str(), "low" | "medium" | "high") {
                    bail!("invalid --visual-objects value: {objects}");
                }
            }
            value if value.starts_with("--visual-objects=") => {
                objects = value["--visual-objects=".len()..].to_ascii_lowercase();
                if !matches!(objects.as_str(), "low" | "medium" | "high") {
                    bail!("invalid --visual-objects value: {objects}");
                }
            }
            value => bail!("unknown test option: {value}"),
        }
        index += 1;
    }
    if android && desktop {
        bail!("choose one platform or use --end-to-end without --android/--desktop");
    }
    if requested_end_to_end && (android || desktop) {
        bail!("--end-to-end cannot be combined with --android or --desktop");
    }
    let end_to_end = requested_end_to_end;
    if sandbox && android {
        eprintln!(
            "Felrax test: Android sandbox enabled; an AVD will be started/selected before build and install"
        );
    } else if sandbox && end_to_end {
        eprintln!("Felrax test: desktop and Android sandboxes enabled; isolated data");
    } else if sandbox {
        eprintln!("Felrax test: desktop sandbox enabled; using isolated data");
    } else if android || end_to_end {
        eprintln!("Felrax test: using the connected physical Android device and real desktop data");
    } else {
        eprintln!("Felrax test: using real desktop data");
    }
    let mut command = Command::new(if cfg!(windows) { "python" } else { "python3" });
    command
        .current_dir(workspace)
        .arg("tools/stress/harness.py");
    if end_to_end {
        command.arg("--platform").arg("desktop").arg("--end-to-end");
    } else if android {
        command.arg("--platform").arg("android");
    } else {
        command.arg("--platform").arg("desktop");
    }
    if sandbox {
        command.arg("--sandbox");
    }
    command.arg("--visual-objects").arg(objects);
    if let Some(mode) = mode {
        command.arg(format!("--{mode}"));
    }
    run_checked(&mut command)
}

fn run_headless_test(options: &[String]) -> Result<()> {
    let mut config = felrax_core::stress::StressConfig::default();
    let mut json_path = None;
    let mut index = 0;
    while index < options.len() {
        match options[index].as_str() {
            "--mode" => {
                index += 1;
                let value = options
                    .get(index)
                    .context("--mode requires all, history, stream-burst or cache")?;
                config.mode = match value.as_str() {
                    "all" => felrax_core::stress::StressMode::All,
                    "history" => felrax_core::stress::StressMode::History,
                    "stream-burst" => felrax_core::stress::StressMode::StreamBurst,
                    "cache" => felrax_core::stress::StressMode::Cache,
                    _ => bail!("invalid --mode value: {value}"),
                };
            }
            "--messages" => {
                index += 1;
                config.message_counts = parse_stress_counts(options.get(index), "messages")?;
            }
            "--object-rates" => {
                index += 1;
                config.object_rates = parse_stress_counts(options.get(index), "object-rates")?;
            }
            "--camera-steps" => {
                index += 1;
                config.camera_steps = parse_stress_number(options.get(index), "camera-steps")?;
            }
            "--seed" => {
                index += 1;
                let value = options.get(index).context("--seed requires a number")?;
                config.seed = value
                    .strip_prefix("0x")
                    .or_else(|| value.strip_prefix("0X"))
                    .map(|hex| u64::from_str_radix(hex, 16))
                    .unwrap_or_else(|| value.parse())
                    .with_context(|| format!("invalid seed: {value}"))?;
            }
            "--json" => {
                index += 1;
                json_path = Some(PathBuf::from(
                    options.get(index).context("--json requires a path")?,
                ));
            }
            "--fixture" => {
                index += 1;
                config.fixture_dir = Some(PathBuf::from(
                    options.get(index).context("--fixture requires a path")?,
                ));
            }
            "--fixture-objects" => {
                index += 1;
                config.fixture_objects =
                    parse_stress_number(options.get(index), "fixture-objects")?;
            }
            "--duration-ms" => {
                index += 1;
                config.object_duration_ms =
                    parse_stress_number(options.get(index), "duration-ms")? as u64;
            }
            "--headless" => {}
            value => bail!("unknown test option: {value}"),
        }
        index += 1;
    }

    eprintln!(
        "Felrax test headless started mode={} message_counts={:?}",
        match config.mode {
            felrax_core::stress::StressMode::All => "all",
            felrax_core::stress::StressMode::History => "history",
            felrax_core::stress::StressMode::StreamBurst => "stream-burst",
            felrax_core::stress::StressMode::Cache => "cache",
        },
        config.message_counts,
    );
    let report = felrax_core::stress::run(&config);
    for scenario in &report.scenarios {
        eprintln!(
            "Felrax test scenario={} items={} retained={} bytes={} elapsed_ms={}",
            scenario.name, scenario.items, scenario.retained, scenario.bytes, scenario.elapsed_ms,
        );
    }
    let output = serde_json::to_string_pretty(&report).context("serialize stress report")?;
    println!("{output}");
    if let Some(path) = json_path {
        fs::write(&path, format!("{output}\n"))
            .with_context(|| format!("write stress report {}", path.display()))?;
    }
    if report.checks.iter().any(|check| !check.passed) {
        bail!("test invariants failed")
    }
    eprintln!(
        "Felrax test headless finished mode={} scenarios={} checks=passed",
        match config.mode {
            felrax_core::stress::StressMode::All => "all",
            felrax_core::stress::StressMode::History => "history",
            felrax_core::stress::StressMode::StreamBurst => "stream-burst",
            felrax_core::stress::StressMode::Cache => "cache",
        },
        report.scenarios.len(),
    );
    Ok(())
}

fn parse_stress_number(value: Option<&String>, name: &str) -> Result<usize> {
    value
        .with_context(|| format!("--{name} requires a number"))?
        .parse()
        .with_context(|| format!("invalid --{name} value"))
}

fn parse_stress_counts(value: Option<&String>, name: &str) -> Result<Vec<usize>> {
    let value = value.with_context(|| format!("--{name} requires comma-separated numbers"))?;
    let values = value
        .split(',')
        .map(|item| {
            item.trim()
                .parse()
                .with_context(|| format!("invalid --{name} value: {item}"))
        })
        .collect::<Result<Vec<usize>>>()?;
    if values.is_empty() || values.contains(&0) {
        bail!("--{name} must contain positive numbers")
    }
    Ok(values)
}

fn start_selected(workspace: &Path, options: &[String]) -> Result<()> {
    let android = options
        .iter()
        .filter(|option| option.as_str() == "--android")
        .count();
    let webview = options
        .iter()
        .filter(|option| option.as_str() == "--webview")
        .count();
    let tauri_native = options
        .iter()
        .filter(|option| matches!(option.as_str(), "--tauri-native" | "--native-egui"))
        .count();
    let android_native_webview = options
        .iter()
        .filter(|option| option.as_str() == "--native-webview")
        .count();
    if android > 1
        || webview > 1
        || tauri_native > 1
        || android_native_webview > 1
        || options.iter().any(|option| {
            !matches!(
                option.as_str(),
                "--android" | "--webview" | "--tauri-native" | "--native-egui" | "--native-webview"
            )
        })
    {
        bail!("usage: felrax start [--android] [--webview] [--tauri-native] [--native-webview]");
    }
    if tauri_native == 1 && (android == 1 || webview == 1 || android_native_webview == 1) {
        bail!(
            "--tauri-native is a desktop target and cannot be combined with --android or --webview"
        );
    }
    if android_native_webview == 1 && webview == 1 {
        bail!("--native-webview cannot be combined with --webview");
    }
    match (
        android == 1,
        webview == 1,
        tauri_native == 1,
        android_native_webview == 1,
    ) {
        (false, false, false, false) => start_desktop(workspace),
        (false, true, false, false) => start_webview(workspace),
        (false, false, true, false) => start_tauri_native(workspace),
        (false, false, false, true) => start_tauri_native(workspace),
        (true, false, false, false) => start_android(workspace),
        (true, true, false, false) => start_android_webview(workspace),
        (true, false, false, true) => start_android_native_webview(workspace),
        _ => unreachable!("validated Felrax start target combination"),
    }
}

fn start_plugin(workspace: &Path, options: &[String]) -> Result<()> {
    let mut id = "network";
    let mut android = false;
    let mut webview = false;
    for option in options {
        match option.as_str() {
            "--android" => android = true,
            "--webview" => webview = true,
            "--desktop" => {}
            value if !value.starts_with('-') && id == "network" => id = value,
            _ => bail!("usage: felrax plugin [network] [--desktop|--webview|--android]"),
        }
    }
    if android && webview {
        bail!("choose only one plugin target: --desktop, --webview, or --android");
    }
    if android {
        plugin_android_dev(workspace, id)
    } else {
        plugin_dev(workspace, id, webview)
    }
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
    let running = native_desktop_processes(workspace);
    let sandbox = env::var_os("FELRAX_STRESS_SANDBOX").is_some_and(|value| value == "1");
    if !running.is_empty() && !sandbox {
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
    let mut command = Command::new("cargo");
    command
        .args(["run", "-p", "felrax-desktop"])
        .env("FELRAX_WORKSPACE", workspace)
        .current_dir(workspace);
    configure_development_environment(&mut command);
    run_checked(&mut command)
}

fn start_webview(workspace: &Path) -> Result<()> {
    let running = desktop_webview_processes(workspace);
    if !running.is_empty() {
        println!(
            "A Felrax Desktop frontend is already running (PID {}). Stop it before starting the WebView frontend.",
            display_pids(&running)
        );
        return Ok(());
    }
    let project = workspace.join("desktop/tauri-app");
    build_wasm(workspace, &[])?;
    let mut sdk_build = Command::new("cargo");
    sdk_build
        .args(["build", "-p", "felrax-desktop-sdk"])
        .current_dir(workspace);
    run_step("Building the Desktop SDK library", &mut sdk_build)?;
    if !project.join("node_modules").is_dir() {
        run_step(
            "Installing the Desktop WebView toolchain",
            Command::new(yarn_command())
                .arg("install")
                .current_dir(&project),
        )?;
    }
    let mut command = Command::new(yarn_command());
    command
        .arg("dev")
        .env("FELRAX_WORKSPACE", workspace)
        .current_dir(project);
    configure_development_environment(&mut command);
    run_checked(&mut command)
}

fn start_tauri_native(workspace: &Path) -> Result<()> {
    let project = workspace.join("desktop/tauri-native-app");
    if !project.is_dir() {
        bail!("native Tauri demo not found at {}", project.display());
    }
    let running = tauri_native_processes(workspace);
    if !running.is_empty() {
        println!(
            "The native Tauri demo is already running (PID {}). Stop it before starting another instance.",
            display_pids(&running)
        );
        return Ok(());
    }

    if !project.join("node_modules").is_dir() {
        run_step(
            "Installing the native Tauri demo toolchain",
            Command::new(yarn_command())
                .arg("install")
                .current_dir(&project),
        )?;
    }
    let mut command = Command::new(yarn_command());
    command
        .arg("dev")
        .env("FELRAX_WORKSPACE", workspace)
        .current_dir(project);
    configure_development_environment(&mut command);
    run_checked(&mut command)
}

#[cfg(windows)]
fn yarn_command() -> &'static str {
    "yarn.cmd"
}

#[cfg(not(windows))]
fn yarn_command() -> &'static str {
    "yarn"
}

#[cfg(windows)]
fn npm_command() -> &'static str {
    "npm.cmd"
}

#[cfg(not(windows))]
fn npm_command() -> &'static str {
    "npm"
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

fn build_npm(workspace: &Path, options: &[String]) -> Result<()> {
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
        "felrax-rest-transport.js",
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
    let version = env::var("FELRAX_VERSION").unwrap_or_else(|_| env!("CARGO_PKG_VERSION").into());
    manifest["version"] = serde_json::Value::String(version.clone());
    manifest["exports"]["./wasm"] = serde_json::Value::String("./felrax_wasm_sdk.js".into());
    manifest["files"] = serde_json::json!([
        "felrax-plugin.js",
        "felrax-plugin.d.ts",
        "felrax-host.js",
        "felrax-runtime.js",
        "felrax-rest-transport.js",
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

fn build_desktop(workspace: &Path, options: &[String]) -> Result<()> {
    let mut release = false;
    let mut target = None::<String>;
    let mut product = "full";
    let mut build_webview = false;
    let mut index = 0;
    while index < options.len() {
        match options[index].as_str() {
            "--release" => release = true,
            "--debug" => release = false,
            "--plugin" => product = "plugin",
            "--full" => product = "full",
            "--webview" => build_webview = true,
            "--no-canvas" => build_webview = false,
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
            _ => bail!(
                "usage: felrax build desktop [--debug|--release] [--plugin|--full] [--webview] [--target <triple>]"
            ),
        }
        index += 1;
    }

    if product == "plugin" && build_webview {
        bail!("--webview is only available with the full Desktop SDK");
    }
    if build_webview {
        build_wasm(workspace, &[])?;
    }

    let cross_windows_msvc = target
        .as_deref()
        .is_some_and(|value| value.ends_with("-pc-windows-msvc"))
        && !cfg!(windows);
    let mut cargo = Command::new("cargo");
    if cross_windows_msvc {
        cargo.args(["xwin", "build"]);
    } else {
        cargo.arg("build");
    }
    let package = if product == "plugin" {
        "felrax-plugin-sdk"
    } else {
        "felrax-desktop-sdk"
    };
    cargo.args(["-p", package]);
    if release {
        cargo.arg("--release");
    }
    if let Some(target) = &target {
        cargo.args(["--target", target]);
    }
    cargo.current_dir(workspace);
    run_step(
        if product == "plugin" {
            "Building Felrax Desktop Plugin SDK"
        } else {
            "Building Felrax Desktop Full SDK"
        },
        &mut cargo,
    )?;

    let profile = if release { "release" } else { "debug" };
    let target_name = target.as_deref().unwrap_or(env::consts::ARCH);
    let library_stem = if product == "plugin" {
        "felrax_plugin_sdk"
    } else {
        "felrax_desktop_sdk"
    };
    let filename = if target_name.contains("windows") || (target.is_none() && cfg!(windows)) {
        format!("{library_stem}.dll")
    } else if target_name.contains("apple") || (target.is_none() && cfg!(target_os = "macos")) {
        format!("lib{library_stem}.dylib")
    } else {
        format!("lib{library_stem}.so")
    };
    let mut build_dir = workspace.join("target");
    if let Some(target) = &target {
        build_dir.push(target);
    }
    build_dir.push(profile);
    let library = build_dir.join(&filename);
    if !library.is_file() {
        bail!(
            "Cargo succeeded but the SDK library is missing at {}",
            library.display()
        );
    }

    let (header, header_name) = if product == "plugin" {
        (
            workspace.join("crates/felrax-plugin-sdk/include/felrax_plugin_sdk.h"),
            "felrax_plugin_sdk.h",
        )
    } else {
        (
            workspace.join("crates/felrax-desktop-sdk/include/felrax_sdk.h"),
            "felrax_sdk.h",
        )
    };
    if !header.is_file() {
        bail!("Felrax SDK header is missing at {}", header.display());
    }

    let stage = workspace
        .join("target/felrax-dist/desktop")
        .join(target.as_deref().unwrap_or(env::consts::OS))
        .join(product);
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
        format!(
            "{}\n",
            env::var("FELRAX_VERSION").unwrap_or_else(|_| env!("CARGO_PKG_VERSION").into())
        ),
    )?;
    for auxiliary in [
        format!("{library_stem}.dll.lib"),
        format!("{library_stem}.lib"),
    ] {
        let source = build_dir.join(&auxiliary);
        if source.is_file() {
            fs::copy(&source, stage.join(auxiliary))
                .with_context(|| format!("copy Desktop SDK auxiliary file {}", source.display()))?;
        }
    }

    let canvas = if build_webview {
        Some(build_web_canvas(workspace)?)
    } else {
        None
    };

    let bytes = fs::metadata(&library)
        .map(|metadata| metadata.len())
        .unwrap_or_default();
    println!(
        "Felrax Desktop {} SDK: {} ({:.1} MiB)",
        if product == "plugin" {
            "Plugin"
        } else {
            "Full"
        },
        library.display(),
        bytes as f64 / (1024.0 * 1024.0)
    );
    println!("Felrax SDK header:  {}", header.display());
    println!("Felrax Desktop SDK package: {}", stage.display());
    if let Some(canvas) = canvas {
        println!("Felrax web canvas:  {}", canvas.display());
    }
    Ok(())
}

fn build_web_canvas(workspace: &Path) -> Result<PathBuf> {
    let web = workspace.join("web/felrax-web");
    if !web.is_dir() {
        bail!("Felrax web canvas project not found at {}", web.display());
    }

    let yarn = if cfg!(target_os = "windows") {
        "yarn.cmd"
    } else {
        "yarn"
    };
    let mut install = Command::new(yarn);
    install.args(["install", "--non-interactive"]);
    if web.join("yarn.lock").is_file() {
        install.arg("--frozen-lockfile");
    }
    install.current_dir(&web);
    run_step("Installing Felrax web canvas dependencies", &mut install)?;

    let mut build = Command::new(yarn);
    build.args(["run", "build:hosted"]).current_dir(&web);
    run_step("Building Felrax web canvas", &mut build)?;

    let dist = web.join("dist");
    if !dist.is_dir() {
        bail!("web canvas build produced no dist at {}", dist.display());
    }
    Ok(dist)
}

fn build_android(workspace: &Path, options: &[String]) -> Result<()> {
    let mut product = "full";
    for option in options {
        match option.as_str() {
            "--release" | "--debug" => {}
            "--plugin" => product = "plugin",
            "--full" => product = "full",
            "--webview" => product = "webview",
            "--all" => product = "all",
            _ => bail!(
                "usage: felrax build android [--debug|--release] [--plugin|--full|--webview|--all]"
            ),
        }
    }

    let android = workspace.join("android");
    if !android.is_dir() {
        bail!("Android project not found at {}", android.display());
    }

    publish_android_product(workspace, product)?;

    let version =
        env::var("FELRAX_VERSION").unwrap_or_else(|_| env!("CARGO_PKG_VERSION").to_owned());
    let artifact = match product {
        "plugin" => "felrax-android-plugin-api",
        "webview" => "felrax-android-webview",
        _ => "felrax-android-sdk",
    };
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

fn publish_android_sdk(workspace: &Path) -> Result<()> {
    publish_android_product(workspace, "full")
}

fn publish_android_webview_sdk(workspace: &Path) -> Result<()> {
    publish_android_product(workspace, "webview")
}

fn publish_android_product(workspace: &Path, product: &str) -> Result<()> {
    let android = workspace.join("android");
    let mut command = gradle(&android)?;
    command.arg(match product {
        "plugin" => "publishAndroidPluginSdk",
        "full" => "publishAndroidFullSdk",
        "webview" => "publishAndroidWebViewSdk",
        "all" => "publishAllAndroidSdks",
        _ => return Err(anyhow::anyhow!("unsupported Android SDK product {product}")),
    });
    run_step("Building Felrax Android SDK locally", &mut command)
}

fn publish_android_plugin_api(workspace: &Path) -> Result<()> {
    let android = workspace.join("android");
    let mut command = gradle(&android)?;
    command.arg(":sdk:publishReleasePublicationToFelraxRepository");
    run_step("Building Felrax Android Plugin API locally", &mut command)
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
    let mut running = native_desktop_processes(workspace);
    running.extend(desktop_webview_processes(workspace));
    running.extend(tauri_native_processes(workspace));
    running
}

fn native_desktop_processes(workspace: &Path) -> Vec<Pid> {
    let native = workspace
        .join("target/debug")
        .join(format!("felrax-desktop{}", env::consts::EXE_SUFFIX));
    processes_for_executables([native])
}

fn desktop_webview_processes(workspace: &Path) -> Vec<Pid> {
    let workspace_target = workspace
        .join("target/debug")
        .join(format!("felrax-desktop-webview{}", env::consts::EXE_SUFFIX));
    let project_target = workspace
        .join("desktop/tauri-app/src-tauri/target/debug")
        .join(format!("felrax-desktop-webview{}", env::consts::EXE_SUFFIX));
    processes_for_executables([workspace_target, project_target])
}

fn tauri_native_processes(workspace: &Path) -> Vec<Pid> {
    let workspace_target = workspace.join("target/debug").join(format!(
        "felrax-tauri-native-egui-demo{}",
        env::consts::EXE_SUFFIX
    ));
    let project_target = workspace
        .join("desktop/tauri-native-app/src-tauri/target/debug")
        .join(format!(
            "felrax-tauri-native-egui-demo{}",
            env::consts::EXE_SUFFIX
        ));
    processes_for_executables([workspace_target, project_target])
}

fn plugin_processes(workspace: &Path) -> Vec<Pid> {
    let mut running = plugin_processes_for_target(workspace, false);
    running.extend(plugin_processes_for_target(workspace, true));
    running
}

fn plugin_processes_for_target(workspace: &Path, webview: bool) -> Vec<Pid> {
    let target = plugin_target_dir(workspace, webview);
    let executable = target.join(format!(
        "felrax-desktop-network-plugin{}",
        env::consts::EXE_SUFFIX
    ));
    processes_for_executables([executable])
}

fn plugin_target_dir(workspace: &Path, webview: bool) -> PathBuf {
    workspace.join(if webview {
        "desktop/.dev/webview-plugins/network"
    } else {
        "desktop/.dev/plugins/network"
    })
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

fn stop_plugin_instances(workspace: &Path, webview: bool) -> Result<()> {
    let running = plugin_processes_for_target(workspace, webview);
    if running.is_empty() {
        return Ok(());
    }
    println!("Stopping the previous development plugin...");
    stop_processes(&running)?;
    let started = Instant::now();
    while !plugin_processes_for_target(workspace, webview).is_empty() {
        if started.elapsed() >= Duration::from_secs(5) {
            bail!("development plugin did not stop within 5 seconds");
        }
        thread::sleep(Duration::from_millis(100));
    }
    Ok(())
}

fn start_android(workspace: &Path) -> Result<()> {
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
                "ee.felrax.android/.FelraxLauncherActivity",
            ])
            .current_dir(workspace),
    )?;
    wait_for_android_ui(workspace)?;
    follow_android_logs(false)
}

fn start_android_webview(workspace: &Path) -> Result<()> {
    let android = workspace.join("android");
    adb_best_effort(workspace, &["shell", "input", "keyevent", "KEYCODE_WAKEUP"]);
    adb_best_effort(workspace, &["shell", "wm", "dismiss-keyguard"]);
    adb_best_effort(workspace, &["shell", "cmd", "statusbar", "collapse"]);
    publish_android_webview_sdk(workspace)?;
    let mut command = gradle(&android)?;
    command.arg(":webview:installDebug");
    run_step(
        "Building and installing Felrax Android WebView",
        &mut command,
    )?;
    let server_url =
        env::var_os("FELRAX_SERVER_URL").unwrap_or_else(|| "http://212.227.39.208:8080".into());
    if server_url == "http://127.0.0.1:8080" {
        adb_best_effort(workspace, &["reverse", "tcp:8080", "tcp:8080"]);
    }
    let mut launch = Command::new("adb");
    launch.args([
        "shell",
        "am",
        "start",
        "-W",
        "-n",
        "ee.felrax.android.webview/.FelraxWebViewActivity",
    ]);
    launch.arg("--es").arg("felrax.serverUrl").arg(server_url);
    run_step(
        "Starting standalone Felrax Android WebView",
        launch.current_dir(workspace),
    )?;
    follow_android_logs(false)
}

fn start_android_native_webview(workspace: &Path) -> Result<()> {
    let android = workspace.join("android");
    adb_best_effort(workspace, &["shell", "input", "keyevent", "KEYCODE_WAKEUP"]);
    adb_best_effort(workspace, &["shell", "wm", "dismiss-keyguard"]);
    adb_best_effort(workspace, &["shell", "cmd", "statusbar", "collapse"]);
    publish_android_sdk(workspace)?;
    let mut command = gradle(&android)?;
    command.arg(":native-webview:installDebug");
    run_step(
        "Building and installing Felrax Android native/WebView demo",
        &mut command,
    )?;
    let server_url =
        env::var_os("FELRAX_SERVER_URL").unwrap_or_else(|| "http://212.227.39.208:8080".into());
    run_step(
        "Starting Felrax Android native/WebView demo",
        Command::new("adb")
            .args([
                "shell",
                "am",
                "start",
                "-W",
                "-n",
                "ee.felrax.android.nativewebview/ee.felrax.android.nativewebview.NativeWebViewDemoActivity",
            ])
            .arg("--es")
            .arg("felrax.serverUrl")
            .arg(server_url)
            .current_dir(workspace),
    )?;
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

fn plugin_dev(workspace: &Path, id: &str, webview: bool) -> Result<()> {
    if id != "network" {
        bail!("unknown workspace desktop plugin '{id}'");
    }
    let frontend = if webview {
        desktop_webview_processes(workspace)
    } else {
        native_desktop_processes(workspace)
    };
    if frontend.is_empty() {
        bail!(
            "the selected Felrax Desktop frontend is not running; start it in another terminal, then run this command again"
        );
    }
    run_step(
        "Building the desktop Plugin SDK",
        Command::new("cargo")
            .args(["build", "-p", "felrax-plugin-sdk"])
            .current_dir(workspace),
    )?;
    run_step(
        "Building the network development plugin",
        Command::new("cargo")
            .args(["build", "-p", "felrax-desktop-network-plugin"])
            .current_dir(workspace),
    )?;

    stop_plugin_instances(workspace, webview)?;

    let source = workspace.join("desktop/plugins/felrax-desktop-network-plugin");
    let target = plugin_target_dir(workspace, webview);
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
            &debug.join("felrax_plugin_sdk.dll"),
            &target.join("felrax_plugin_sdk.dll"),
        )?;
    }
    #[cfg(target_os = "linux")]
    {
        copy(
            &debug.join("felrax-desktop-network-plugin"),
            &target.join("felrax-desktop-network-plugin"),
        )?;
        copy(
            &debug.join("libfelrax_plugin_sdk.so"),
            &target.join("libfelrax_plugin_sdk.so"),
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
        .env(
            "FELRAX_IPC_NAMESPACE",
            if webview { "webview" } else { "default" },
        )
        .current_dir(&target);
    configure_development_environment(&mut command);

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
    publish_android_plugin_api(workspace)?;
    let plugin = workspace.join("android/plugins/felrax-android-network-plugin");
    let mut command = gradle(&plugin)?;
    command.arg(":app:installDebug");
    run_step(
        "Building and installing the Android network plugin",
        &mut command,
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
            "felrax-plugin-network:V",
            "felrax-sdk:V",
            "ee.felrax.android.webview:V",
            "FelraxWebViewActivity:V",
            "felrax-webview:V",
            "felrax-transport:V",
            "WebView:V",
            "*:S",
        ]);
    }
    run_checked(&mut command)
}

fn gradle(directory: &Path) -> Result<Command> {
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

                fs::set_permissions(&executable, permissions).with_context(|| {
                    format!("failed to make {} executable", executable.display())
                })?;
            }
        }

        executable
    };

    let mut command = Command::new(executable);
    command.current_dir(directory);
    Ok(command)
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
    let _console_modes = ConsoleModes::capture();
    let status: ExitStatus = command
        .status()
        .with_context(|| format!("failed to start {display}"))?;
    if !status.success() {
        bail!("{display} exited with {status}");
    }
    Ok(())
}

#[cfg(windows)]
struct ConsoleModes(Vec<(windows_sys::Win32::Foundation::HANDLE, u32)>);

#[cfg(windows)]
impl ConsoleModes {
    fn capture() -> Self {
        use windows_sys::Win32::System::Console::{
            GetConsoleMode, GetStdHandle, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE,
        };

        let mut modes = Vec::with_capacity(2);
        for standard_handle in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE] {
            let handle = unsafe { GetStdHandle(standard_handle) };
            let mut mode = 0;
            if !handle.is_null() && unsafe { GetConsoleMode(handle, &mut mode) } != 0 {
                modes.push((handle, mode));
            }
        }
        Self(modes)
    }
}

#[cfg(windows)]
impl Drop for ConsoleModes {
    fn drop(&mut self) {
        use windows_sys::Win32::System::Console::SetConsoleMode;

        for (handle, mode) in &self.0 {
            unsafe {
                SetConsoleMode(*handle, *mode);
            }
        }
    }
}

#[cfg(not(windows))]
struct ConsoleModes;

#[cfg(not(windows))]
impl ConsoleModes {
    fn capture() -> Self {
        Self
    }
}

fn configure_development_environment(command: &mut Command) {
    if env::var_os("RUST_LOG").is_none() {
        command.env(
            "RUST_LOG",
            "info,felrax=debug,felrax_core=debug,felrax_egui=debug,felrax_desktop=debug,felrax_desktop_webview=debug",
        );
    }
    if env::var_os("RUST_BACKTRACE").is_none() {
        command.env("RUST_BACKTRACE", "1");
    }
}

fn run_step(label: &str, command: &mut Command) -> Result<()> {
    println!("{label}...");
    run_checked(command).with_context(|| format!("{label} failed"))?;
    println!("{label}: successful");
    Ok(())
}

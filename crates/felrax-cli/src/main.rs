//! Felrax CLI entry point and command dispatch.

mod publishing;
mod quality;
mod versioning;

use anyhow::{Context as _, Result, bail};
use clap::{Args, Parser, Subcommand, ValueEnum};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Command, ExitStatus},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};
use sysinfo::{Pid, System};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AndroidProduct {
    Plugin,
    Full,
    All,
}

impl AndroidProduct {
    fn task(self) -> &'static str {
        match self {
            Self::Plugin => "publishAndroidPluginSdk",
            Self::Full => "publishAndroidFullSdk",
            Self::All => "publishAllAndroidSdks",
        }
    }

    fn artifact(self) -> &'static str {
        match self {
            Self::Plugin => "felrax-android-plugin-api",
            Self::Full | Self::All => "felrax-android-sdk",
        }
    }
}

#[derive(Debug, Parser)]
#[command(
    name = "felrax",
    version,
    about = "Felrax development CLI",
    arg_required_else_help = true
)]
struct Cli {
    #[command(subcommand)]
    command: Option<CliCommand>,
}

#[derive(Debug, Subcommand)]
enum CliCommand {
    #[command(about = "Start a Felrax application")]
    Start(StartArgs),
    #[command(about = "Run the Felrax server")]
    Server(PassthroughArgs),
    #[command(about = "Run formatting and Clippy checks across supported platforms")]
    Lint(QualityArgs),
    #[command(about = "Run Rust tests across supported platforms")]
    Test(TestArgs),
    #[command(about = "Run strict Clippy checks and report compiler warnings")]
    Clippy(ClippyArgs),
    #[command(subcommand, about = "Build Felrax packages")]
    Build(BuildCommand),
    #[command(subcommand, about = "Inspect or update the workspace version")]
    Version(VersionCommand),
    #[command(subcommand, about = "Prepare a Felrax release")]
    Release(ReleaseCommand),
}

#[derive(Debug, Args)]
struct StartArgs {
    #[arg(value_enum, default_value = "desktop")]
    target: StartTarget,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
enum StartTarget {
    Desktop,
    Android,
    Web,
}

#[derive(Debug, Args)]
struct PassthroughArgs {
    #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
    options: Vec<String>,
}

#[derive(Debug, Args)]
struct ClippyArgs {
    #[command(flatten)]
    quality: QualityArgs,
    #[arg(
        long,
        help = "Apply machine-applicable Clippy fixes before checking again"
    )]
    fix: bool,
}

#[derive(Debug, Args)]
struct QualityArgs {
    #[arg(
        long,
        value_enum,
        default_value = "host",
        help = "Platform to check (defaults to the host OS; 'all' runs every configured platform)"
    )]
    platform: quality::Platform,
}

#[derive(Debug, Args)]
struct TestArgs {
    #[command(flatten)]
    quality: QualityArgs,
}

#[derive(Debug, Subcommand)]
enum BuildCommand {
    #[command(about = "Build the WASM SDK")]
    Wasm(WasmBuildArgs),
    #[command(about = "Build the npm SDK package")]
    Npm(NpmBuildArgs),
    #[command(about = "Build an Android SDK package")]
    Android(AndroidBuildArgs),
    #[command(about = "Build the Desktop SDK")]
    Desktop(DesktopBuildArgs),
    #[command(about = "Build installable Felrax desktop products")]
    DesktopProducts(DesktopProductsBuildArgs),
}

#[derive(Debug, Args)]
struct WasmBuildArgs {
    #[arg(
        long,
        conflicts_with = "dev",
        help = "Use the fast development profile"
    )]
    fast: bool,
    #[arg(long, conflicts_with = "fast", help = "Use the development profile")]
    dev: bool,
    #[arg(long, help = "Optimize the generated WASM with wasm-opt")]
    opt: bool,
    #[arg(long, help = "Keep JavaScript glue and snippets unbundled")]
    no_bundle: bool,
    #[arg(long, help = "Build the browser standalone package in pkg-browser")]
    standalone: bool,
}

impl WasmBuildArgs {
    fn options(&self) -> Vec<String> {
        let mut options = Vec::new();
        if self.fast {
            options.push("--fast".to_owned());
        }
        if self.dev {
            options.push("--dev".to_owned());
        }
        if self.opt {
            options.push("--opt".to_owned());
        }
        if self.no_bundle {
            options.push("--no-bundle".to_owned());
        }
        if self.standalone {
            options.push("--standalone".to_owned());
        }
        options
    }
}

#[derive(Debug, Args)]
struct NpmBuildArgs {
    #[arg(
        long,
        conflicts_with = "dev",
        help = "Use the fast development profile"
    )]
    fast: bool,
    #[arg(long, conflicts_with = "fast", help = "Use the development profile")]
    dev: bool,
    #[arg(long, help = "Optimize the generated WASM with wasm-opt")]
    opt: bool,
    #[arg(long, help = "Keep JavaScript glue and snippets unbundled")]
    no_bundle: bool,
}

impl NpmBuildArgs {
    fn options(&self) -> Vec<String> {
        let mut options = Vec::new();
        if self.fast {
            options.push("--fast".to_owned());
        }
        if self.dev {
            options.push("--dev".to_owned());
        }
        if self.opt {
            options.push("--opt".to_owned());
        }
        if self.no_bundle {
            options.push("--no-bundle".to_owned());
        }
        options
    }
}

#[derive(Debug, Args)]
struct AndroidBuildArgs {
    #[arg(long, conflicts_with = "release", help = "Build debug artifacts")]
    debug: bool,
    #[arg(long, conflicts_with = "debug", help = "Build release artifacts")]
    release: bool,
    #[arg(long, conflicts_with_all = ["full", "all"], help = "Build the plugin API SDK")]
    plugin: bool,
    #[arg(long, conflicts_with_all = ["plugin", "all"], help = "Build the full Android SDK")]
    full: bool,
    #[arg(long, conflicts_with_all = ["plugin", "full"], help = "Build every Android SDK")]
    all: bool,
}

impl AndroidBuildArgs {
    fn options(&self) -> Vec<String> {
        let mut options = Vec::new();
        if self.debug {
            options.push("--debug".to_owned());
        }
        if self.release {
            options.push("--release".to_owned());
        }
        for (selected, option) in [
            (self.plugin, "--plugin"),
            (self.full, "--full"),
            (self.all, "--all"),
        ] {
            if selected {
                options.push(option.to_owned());
            }
        }
        options
    }
}

#[derive(Debug, Args)]
struct DesktopBuildArgs {
    #[arg(long, conflicts_with = "release", help = "Build debug artifacts")]
    debug: bool,
    #[arg(long, conflicts_with = "debug", help = "Build release artifacts")]
    release: bool,
    #[arg(long, value_name = "TRIPLE", help = "Build for a Rust target triple")]
    target: Option<String>,
}

#[derive(Debug, Args)]
struct DesktopProductsBuildArgs {
    #[arg(
        long,
        conflicts_with = "linux",
        help = "Build the Windows installer (run on Windows)"
    )]
    windows: bool,
    #[arg(
        long,
        conflicts_with = "windows",
        help = "Build Linux .deb, .rpm, Arch package, and .tar.gz products (run on Linux)"
    )]
    linux: bool,
    #[arg(
        long,
        value_name = "VERSION",
        help = "Product version; defaults to the workspace version"
    )]
    version: Option<String>,
    #[arg(
        long,
        value_name = "DIR",
        default_value = "target/desktop-products",
        help = "Output directory, relative to the workspace unless absolute"
    )]
    output: PathBuf,
}

impl DesktopBuildArgs {
    fn options(&self) -> Vec<String> {
        let mut options = Vec::new();
        if self.debug {
            options.push("--debug".to_owned());
        }
        if self.release {
            options.push("--release".to_owned());
        }
        if let Some(target) = &self.target {
            options.push("--target".to_owned());
            options.push(target.clone());
        }
        options
    }
}

#[derive(Debug, Subcommand)]
enum VersionCommand {
    #[command(about = "Show the workspace version")]
    Show,
    #[command(about = "Check that all manifests use the workspace version")]
    Check,
    #[command(about = "Update the version in every manifest")]
    Set {
        version: String,
        #[arg(long)]
        dry_run: bool,
    },
}

#[derive(Debug, Subcommand)]
enum ReleaseCommand {
    #[command(about = "Prepare manifests for a release")]
    Prepare {
        version: String,
        #[arg(long)]
        dry_run: bool,
    },
    #[command(
        subcommand,
        about = "Build and publish artifacts to a supplied repository"
    )]
    Publish(PublishCommand),
}

#[derive(Debug, Subcommand)]
enum PublishCommand {
    #[command(about = "Build and publish Android Maven artifacts and the Desktop SDK")]
    Maven(publishing::MavenPublishArgs),
    #[command(about = "Publish the Felrax Tauri plugin to a Cargo registry")]
    Cargo(publishing::CargoPublishArgs),
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let Some(command) = cli.command else {
        return Ok(());
    };
    let workspace = find_workspace()?;
    match command {
        CliCommand::Start(args) => match args.target {
            StartTarget::Desktop => start_desktop(&workspace),
            StartTarget::Android => start_android(&workspace),
            StartTarget::Web => start_web(&workspace),
        },
        CliCommand::Server(args) => start_server(&workspace, &args.options),
        CliCommand::Lint(args) => quality::lint(&workspace, args.platform),
        CliCommand::Test(args) => quality::test(&workspace, args.quality.platform),
        CliCommand::Clippy(args) => quality::clippy(&workspace, args.quality.platform, args.fix),
        CliCommand::Build(BuildCommand::Wasm(args)) => build_wasm(&workspace, &args.options()),
        CliCommand::Build(BuildCommand::Npm(args)) => build_npm(&workspace, &args.options()),
        CliCommand::Build(BuildCommand::Android(args)) => {
            build_android(&workspace, &args.options())
        }
        CliCommand::Build(BuildCommand::Desktop(args)) => {
            build_desktop(&workspace, &args.options())
        }
        CliCommand::Build(BuildCommand::DesktopProducts(args)) => {
            build_desktop_products(&workspace, &args)
        }
        CliCommand::Version(VersionCommand::Show) => {
            versioning::run_version_command(&workspace, &["show".to_owned()])
        }
        CliCommand::Version(VersionCommand::Check) => {
            versioning::run_version_command(&workspace, &["check".to_owned()])
        }
        CliCommand::Version(VersionCommand::Set { version, dry_run }) => {
            let mut options = vec!["set".to_owned(), version];
            if dry_run {
                options.push("--dry-run".to_owned());
            }
            versioning::run_version_command(&workspace, &options)
        }
        CliCommand::Release(ReleaseCommand::Prepare { version, dry_run }) => {
            let mut options = vec!["prepare".to_owned(), version];
            if dry_run {
                options.push("--dry-run".to_owned());
            }
            versioning::run_release_command(&workspace, &options)
        }
        CliCommand::Release(ReleaseCommand::Publish(PublishCommand::Maven(args))) => {
            publishing::publish_maven(&workspace, &args)
        }
        CliCommand::Release(ReleaseCommand::Publish(PublishCommand::Cargo(args))) => {
            publishing::publish_cargo(&workspace, &args)
        }
    }
}

fn start_server(workspace: &Path, options: &[String]) -> Result<()> {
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
    if !running.is_empty() {
        println!(
            "Felrax Desktop is already running (PID {}). Use `felrax restart` to rebuild and restart it.",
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

fn start_web(workspace: &Path) -> Result<()> {
    let project = workspace.join("web/felrax-web");
    if !project.join("package.json").is_file() {
        bail!("Felrax browser app was not found at {}", project.display());
    }

    build_wasm(workspace, &["--fast".to_owned(), "--standalone".to_owned()])?;

    if !project.join("node_modules/.modules.yaml").is_file() {
        run_step(
            "Installing Felrax Web dependencies",
            &mut pnpm_command(&["install", "--frozen-lockfile"]),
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
        command.arg("crates/felrax-wasm-sdk/build-wasm.sh");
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
            _ => bail!("usage: felrax build desktop [--debug|--release] [--target <triple>]"),
        }
        index += 1;
    }

    let target_triple = target.clone().map(Ok).unwrap_or_else(rust_host_target)?;
    let cross_windows_msvc = target_triple.ends_with("-pc-windows-msvc") && !cfg!(windows);
    let mut cargo = Command::new("cargo");
    if cross_windows_msvc {
        cargo.args(["xwin", "build"]);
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

fn build_desktop_products(workspace: &Path, args: &DesktopProductsBuildArgs) -> Result<()> {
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

pub(crate) fn build_android(workspace: &Path, options: &[String]) -> Result<()> {
    let mut product = AndroidProduct::Full;
    for option in options {
        match option.as_str() {
            "--release" | "--debug" => {}
            "--plugin" => product = AndroidProduct::Plugin,
            "--full" => product = AndroidProduct::Full,
            "--all" => product = AndroidProduct::All,
            _ => bail!("usage: felrax build android [--debug|--release] [--plugin|--full|--all]"),
        }
    }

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

pub(crate) fn rust_host_target() -> Result<String> {
    let output = Command::new("rustc")
        .args(["-vV"])
        .output()
        .context("failed to query the Rust host target")?;
    if !output.status.success() {
        bail!(
            "rustc -vV failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    String::from_utf8(output.stdout)
        .context("rustc -vV returned invalid UTF-8")?
        .lines()
        .find_map(|line| line.strip_prefix("host: ").map(str::to_owned))
        .context("rustc -vV did not report a host target")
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

fn configure_development_environment(command: &mut Command) {
    if env::var_os("RUST_LOG").is_none() {
        command.env(
            "RUST_LOG",
            "info,felrax=debug,felrax_core=debug,felrax_egui=debug,felrax_desktop=debug",
        );
    }
    if env::var_os("RUST_BACKTRACE").is_none() {
        command.env("RUST_BACKTRACE", "1");
    }
}

pub(crate) fn append_rustflag(command: &mut Command, flag: &str) {
    let mut rustflags = command
        .get_envs()
        .find(|(key, _)| *key == "RUSTFLAGS")
        .and_then(|(_, value)| value)
        .map(|value| value.to_string_lossy().into_owned())
        .unwrap_or_else(|| env::var("RUSTFLAGS").unwrap_or_default());
    if !rustflags.is_empty() {
        rustflags.push(' ');
    }
    rustflags.push_str(flag);
    command.env("RUSTFLAGS", rustflags);
}

pub(crate) fn run_step(label: &str, command: &mut Command) -> Result<()> {
    println!("{label}...");
    run_checked(command).with_context(|| format!("{label} failed"))?;
    println!("{label}: successful");
    Ok(())
}

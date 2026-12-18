//! Felrax CLI entry point and command dispatch.

mod build;
mod publishing;
mod quality;
mod start;
mod versioning;

pub(crate) use build::{build_android, build_desktop};

use anyhow::{Context as _, Result, bail};
use clap::{Args, Parser, Subcommand, ValueEnum};
use std::{
    env,
    path::{Path, PathBuf},
    process::{Command, ExitStatus},
};

#[cfg(not(windows))]
use std::fs;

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
    name = "felrax-cli",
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
    let workspace = start::find_workspace()?;
    match command {
        CliCommand::Start(args) => match args.target {
            StartTarget::Desktop => start::start_desktop(&workspace),
            StartTarget::Android => start::start_android(&workspace),
            StartTarget::Web => start::start_web(&workspace),
        },
        CliCommand::Server(args) => start::start_server(&workspace, &args.options),
        CliCommand::Lint(args) => quality::lint(&workspace, args.platform),
        CliCommand::Test(args) => quality::test(&workspace, args.quality.platform),
        CliCommand::Clippy(args) => quality::clippy(&workspace, args.quality.platform, args.fix),
        CliCommand::Build(BuildCommand::Wasm(args)) => {
            build::build_wasm(&workspace, &args.options())
        }
        CliCommand::Build(BuildCommand::Npm(args)) => build::build_npm(&workspace, &args.options()),
        CliCommand::Build(BuildCommand::Android(args)) => {
            build::build_android(&workspace, &args.options())
        }
        CliCommand::Build(BuildCommand::Desktop(args)) => {
            build::build_desktop(&workspace, &args.options())
        }
        CliCommand::Build(BuildCommand::DesktopProducts(args)) => {
            build::build_desktop_products(&workspace, &args)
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

#[cfg(windows)]
fn npm_command() -> &'static str {
    "npm.cmd"
}

#[cfg(not(windows))]
fn npm_command() -> &'static str {
    "npm"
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

pub(crate) fn configure_xwin_mozjpeg(command: &mut Command) {
    // mozjpeg-sys needs this header when compiling with clang-cl.
    command.env("CFLAGS_x86_64-pc-windows-msvc", "-DHAVE_INTRIN_H");
}

pub(crate) fn run_step(label: &str, command: &mut Command) -> Result<()> {
    println!("{label}...");
    run_checked(command).with_context(|| format!("{label} failed"))?;
    println!("{label}: successful");
    Ok(())
}

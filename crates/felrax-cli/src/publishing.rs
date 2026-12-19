//! Package publishing and release orchestration.

use anyhow::{Context as _, Result, bail};
use clap::Args;
use std::{env, path::Path, process::Command};

#[derive(Debug, Args)]
pub(crate) struct MavenPublishArgs {
    #[arg(long, help = "Maven hosted repository URL")]
    pub(crate) repository_url: String,
    #[arg(
        long,
        help = "Repository username; otherwise FELRAX_REPOSITORY_USERNAME"
    )]
    pub(crate) username: Option<String>,
    #[arg(
        long,
        help = "Repository password; otherwise FELRAX_REPOSITORY_PASSWORD"
    )]
    pub(crate) password: Option<String>,
    #[arg(long, help = "Bearer token; otherwise FELRAX_REPOSITORY_TOKEN")]
    pub(crate) token: Option<String>,
    #[arg(long, help = "Do not rebuild local artifacts")]
    pub(crate) skip_build: bool,
    #[arg(long, help = "Validate and list uploads without sending them")]
    pub(crate) dry_run: bool,
}

#[derive(Debug, Args)]
pub(crate) struct CargoPublishArgs {
    #[arg(long, help = "Cargo registry index URL")]
    pub(crate) repository_url: String,
    #[arg(long, help = "Cargo registry token; otherwise FELRAX_REPOSITORY_TOKEN")]
    pub(crate) token: Option<String>,
    #[arg(long, help = "Do not rebuild the local Desktop SDK")]
    pub(crate) skip_build: bool,
    #[arg(long, help = "Allow publishing from a dirty working tree")]
    pub(crate) allow_dirty: bool,
}

pub(crate) fn publish_maven(workspace: &Path, args: &MavenPublishArgs) -> Result<()> {
    let version = super::versioning::workspace_version(workspace)?;
    if !args.skip_build {
        super::build::build_android_release(workspace, super::AndroidProduct::Full)?;
        super::build_desktop(workspace, &["--release".into()])?;
    }

    let maven_repository = workspace.join("android/build/repository");
    let desktop_root = workspace.join("target/felrax-dist/desktop");
    let desktop_zip = workspace.join(format!("target/felrax-desktop-sdk-{version}.zip"));
    package_bundle(
        workspace,
        &version,
        &maven_repository,
        &desktop_root,
        &desktop_zip,
    )?;

    let python = python_command();
    let mut command = Command::new(python);
    command
        .arg(workspace.join("scripts/release/publish-maven.py"))
        .args(["--repository-url", &args.repository_url])
        .args([
            "--maven-repository",
            maven_repository.to_string_lossy().as_ref(),
        ])
        .args(["--desktop-zip", desktop_zip.to_string_lossy().as_ref()])
        .args(["--version", &version])
        .current_dir(workspace);

    let username = credential(args.username.as_deref(), "FELRAX_REPOSITORY_USERNAME");
    let password = credential(args.password.as_deref(), "FELRAX_REPOSITORY_PASSWORD");
    let token = credential(args.token.as_deref(), "FELRAX_REPOSITORY_TOKEN");
    if token.is_some() && (username.is_some() || password.is_some()) {
        bail!("use either a repository token or username/password, not both");
    }
    if username.is_some() != password.is_some() {
        bail!("repository username and password must be provided together");
    }
    if let Some(username) = username {
        command.args(["--username", &username]);
    }
    if let Some(password) = password {
        command.args(["--password", &password]);
    }
    if let Some(token) = token {
        command.args(["--token", &token]);
    }
    if args.dry_run {
        command.arg("--dry-run");
    }

    super::run_step("Publishing Maven artifacts", &mut command)
}

pub(crate) fn publish_cargo(workspace: &Path, args: &CargoPublishArgs) -> Result<()> {
    let version = super::versioning::workspace_version(workspace)?;
    if !args.skip_build {
        super::build_desktop(workspace, &["--release".into()])?;
    }

    let token = credential(args.token.as_deref(), "FELRAX_REPOSITORY_TOKEN")
        .context("Cargo publishing requires --token or FELRAX_REPOSITORY_TOKEN")?;
    let target = super::rust_host_target()?;
    let sdk_dir = workspace.join("target/felrax-dist/desktop").join(&target);
    if !sdk_dir.join("VERSION").is_file() {
        bail!(
            "local Desktop SDK is missing at {}; run `felrax-cli build desktop --release`",
            sdk_dir.display()
        );
    }

    let mut command = Command::new("cargo");
    let index = cargo_index_url(&args.repository_url);
    command
        .args([
            "publish",
            "--package",
            "felrax-tauri-plugin",
            "--locked",
            "--registry",
            "felrax",
            "--config",
            &format!("registries.felrax.index=\"{index}\""),
            "--config",
            "registries.felrax.credential-provider=\"cargo:token\"",
        ])
        .env("CARGO_REGISTRIES_FELRAX_TOKEN", token)
        .env("FELRAX_DESKTOP_SDK_DIR", &sdk_dir)
        .current_dir(workspace);
    super::append_rustflag(&mut command, "-C debug-assertions=no");
    if args.allow_dirty {
        command.arg("--allow-dirty");
    }

    super::run_step(
        &format!("Publishing felrax-tauri-plugin {version} to Cargo registry"),
        &mut command,
    )
}

fn package_bundle(
    workspace: &Path,
    version: &str,
    maven_repository: &Path,
    desktop_root: &Path,
    output: &Path,
) -> Result<()> {
    let mut command = Command::new(python_command());
    command
        .arg(workspace.join("scripts/release/package-sdk-zip.py"))
        .args(["--version", version])
        .args([
            "--maven-repository",
            maven_repository.to_string_lossy().as_ref(),
        ])
        .args(["--desktop-root", desktop_root.to_string_lossy().as_ref()])
        .args(["--output", output.to_string_lossy().as_ref()])
        .current_dir(workspace);
    super::run_step("Assembling Felrax SDK bundle", &mut command)
}

fn credential(value: Option<&str>, environment: &str) -> Option<String> {
    value
        .map(str::to_owned)
        .or_else(|| env::var(environment).ok())
}

fn cargo_index_url(url: &str) -> String {
    let normalized = url.trim_end_matches('/');
    if normalized.starts_with("sparse+") || normalized.starts_with("git+") {
        format!("{normalized}/")
    } else {
        format!("sparse+{normalized}/")
    }
}

fn python_command() -> &'static str {
    if cfg!(windows) { "python" } else { "python3" }
}

#[cfg(test)]
mod tests {
    use super::cargo_index_url;

    #[test]
    fn cargo_index_url_always_has_required_trailing_slash() {
        assert_eq!(
            cargo_index_url("https://nexus.example/repository/felrax-cargo"),
            "sparse+https://nexus.example/repository/felrax-cargo/"
        );
        assert_eq!(
            cargo_index_url("sparse+https://nexus.example/repository/felrax-cargo/"),
            "sparse+https://nexus.example/repository/felrax-cargo/"
        );
        assert_eq!(
            cargo_index_url("git+https://example.com/index"),
            "git+https://example.com/index/"
        );
    }
}

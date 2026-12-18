//! Release version parsing and validation.

use anyhow::{Context as _, Result, bail};
use semver::Version;
use std::{fs, path::Path, process::Command};
use toml_edit::{DocumentMut, value};

const CARGO_MANIFEST: &str = "Cargo.toml";
const NPM_MANIFEST: &str = "crates/felrax-wasm-sdk/package.json";
const GRADLE_BUILD: &str = "android/build.gradle.kts";
const ANDROID_SAMPLE_BUILD: &str = "samples/felrax-android-network-plugin/build.gradle.kts";
const INTERNAL_CARGO_MANIFESTS: &[&str] = &[
    "crates/felrax-core/Cargo.toml",
    "crates/felrax-network-plugin/Cargo.toml",
    "crates/felrax-tauri-plugin/Cargo.toml",
    "crates/felrax-wasm-sdk/Cargo.toml",
];

pub fn run_version_command(workspace: &Path, options: &[String]) -> Result<()> {
    match options {
        [] => {
            println!("{}", workspace_version(workspace)?);
            Ok(())
        }
        [command] if command == "show" => {
            println!("{}", workspace_version(workspace)?);
            Ok(())
        }
        [command] if command == "check" => check_versions(workspace),
        [command, version] if command == "set" => set_version(workspace, version, false),
        [command, version, flag] if command == "set" && flag == "--dry-run" => {
            set_version(workspace, version, true)
        }
        _ => bail!(
            "usage: felrax-cli version [show|check] | felrax-cli version set <version> [--dry-run]"
        ),
    }
}

pub fn run_release_command(workspace: &Path, options: &[String]) -> Result<()> {
    let (version, dry_run) = match options {
        [version] => (version.as_str(), false),
        [version, flag] if flag == "--dry-run" => (version.as_str(), true),
        [prepare, version] if prepare == "prepare" => (version.as_str(), false),
        [prepare, version, flag] if prepare == "prepare" && flag == "--dry-run" => {
            (version.as_str(), true)
        }
        _ => bail!("usage: felrax-cli release [prepare] <version> [--dry-run]"),
    };

    set_version(workspace, version, dry_run)?;
    if dry_run {
        println!("Dry run only: no files, Git tags, packages, or remotes were changed.");
    } else {
        println!("Release {version} prepared locally; review and commit the changed manifests.");
        println!("After the release commit is ready, create the tag with: git tag {version}");
        println!("Pushing the tag and running the manual publish job remain explicit steps.");
    }
    Ok(())
}

pub fn workspace_version(workspace: &Path) -> Result<String> {
    let content = read(workspace, CARGO_MANIFEST)?;
    cargo_version(&content)
}

fn check_versions(workspace: &Path) -> Result<()> {
    let expected = workspace_version(workspace)?;
    let npm = npm_version(&read(workspace, NPM_MANIFEST)?)?;
    let gradle = gradle_version(&read(workspace, GRADLE_BUILD)?)?;
    let android_sample = gradle_version(&read(workspace, ANDROID_SAMPLE_BUILD)?)?;

    let mut mismatches = Vec::new();
    if npm != expected {
        mismatches.push(format!("{NPM_MANIFEST}: {npm}"));
    }
    if gradle != expected {
        mismatches.push(format!("{GRADLE_BUILD}: {gradle}"));
    }
    if android_sample != expected {
        mismatches.push(format!("{ANDROID_SAMPLE_BUILD}: {android_sample}"));
    }
    let internal_manifests = [CARGO_MANIFEST]
        .into_iter()
        .chain(INTERNAL_CARGO_MANIFESTS.iter().copied());
    for path in internal_manifests {
        let content = read(workspace, path)?;
        let versions = internal_dependency_versions(&content);
        if versions.iter().any(|found| *found != expected) {
            let found = versions
                .iter()
                .map(|version| (*version).to_owned())
                .collect::<Vec<_>>();
            mismatches.push(format!(
                "{path}: internal dependency versions use {found:?}"
            ));
        }
    }
    if !mismatches.is_empty() {
        bail!(
            "Felrax versions do not match {CARGO_MANIFEST} ({expected}):\n  {}\nRun `felrax-cli version set {expected}` to synchronize them.",
            mismatches.join("\n  ")
        );
    }

    resolve_lockfile(workspace, true)?;
    println!("Felrax version {expected}: manifests and Cargo.lock match");
    Ok(())
}

fn resolve_lockfile(workspace: &Path, locked: bool) -> Result<()> {
    // --no-deps skips dependency resolution and leaves workspace versions stale.
    let mut cargo = Command::new("cargo");
    cargo
        .current_dir(workspace)
        .args(["metadata", "--format-version", "1"]);
    if locked {
        cargo.arg("--locked");
    }
    let output = cargo
        .stdout(std::process::Stdio::null())
        .output()
        .context("run cargo metadata")?;
    if !output.status.success() {
        bail!(
            "Cargo.lock resolution failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(())
}

fn set_version(workspace: &Path, version: &str, dry_run: bool) -> Result<()> {
    validate_version(version)?;

    let files = [
        CARGO_MANIFEST,
        NPM_MANIFEST,
        GRADLE_BUILD,
        ANDROID_SAMPLE_BUILD,
    ]
    .into_iter()
    .chain(INTERNAL_CARGO_MANIFESTS.iter().copied())
    .collect::<Vec<_>>();
    let originals = files
        .iter()
        .map(|path| read(workspace, path).map(|content| (*path, content)))
        .collect::<Result<Vec<_>>>()?;
    let updated = originals
        .iter()
        .map(|(path, content)| match *path {
            CARGO_MANIFEST => {
                let content = update_cargo_version(content, version)?;
                update_internal_dependency_versions(&content, version)
            }
            NPM_MANIFEST => update_npm_version(content, version),
            GRADLE_BUILD | ANDROID_SAMPLE_BUILD => update_gradle_version(content, version),
            _ => update_internal_dependency_versions(content, version),
        })
        .collect::<Result<Vec<_>>>()?;
    let changed = originals
        .iter()
        .zip(&updated)
        .filter_map(|((path, original), replacement)| (original != replacement).then_some(*path))
        .collect::<Vec<_>>();

    if dry_run {
        println!("Felrax release version would be {version}");
        if changed.is_empty() {
            check_versions(workspace)?;
        } else {
            println!("Would update:");
            for path in changed {
                println!("  {path}");
            }
            println!("  Cargo.lock (refreshed by Cargo if needed)");
        }
        return Ok(());
    }

    let lock_path = workspace.join("Cargo.lock");
    let original_lock = fs::read(&lock_path).ok();
    for ((path, _), replacement) in originals.iter().zip(&updated) {
        if changed.contains(path) {
            fs::write(workspace.join(path), replacement)
                .with_context(|| format!("write {path}"))?;
        }
    }

    if let Err(error) = resolve_lockfile(workspace, false).and_then(|_| check_versions(workspace)) {
        for (path, original) in &originals {
            let _ = fs::write(workspace.join(path), original);
        }
        if let Some(lock) = original_lock {
            let _ = fs::write(&lock_path, lock);
        }
        return Err(error).context("version update was rolled back");
    }

    println!("Updated Felrax version to {version}");
    for path in changed {
        println!("  {path}");
    }
    println!("  Cargo.lock");
    Ok(())
}

fn validate_version(version: &str) -> Result<()> {
    let parsed =
        Version::parse(version).with_context(|| format!("invalid SemVer version: {version}"))?;
    if parsed.build.is_empty() {
        Ok(())
    } else {
        bail!(
            "release versions cannot contain SemVer build metadata (`+{}`)",
            parsed.build
        )
    }
}

fn read(workspace: &Path, relative: &str) -> Result<String> {
    fs::read_to_string(workspace.join(relative)).with_context(|| format!("read {relative}"))
}

fn cargo_version(content: &str) -> Result<String> {
    let document = content
        .parse::<DocumentMut>()
        .context("parse workspace Cargo.toml")?;
    document["workspace"]["package"]["version"]
        .as_str()
        .map(str::to_owned)
        .context("Cargo.toml is missing workspace.package.version")
}

fn npm_version(content: &str) -> Result<String> {
    let manifest: serde_json::Value =
        serde_json::from_str(content).context("parse npm package.json")?;
    manifest["version"]
        .as_str()
        .map(str::to_owned)
        .context("npm package.json is missing version")
}

fn gradle_version(content: &str) -> Result<String> {
    quoted_value_after(content, "version =")
        .map(str::to_owned)
        .context("Gradle build is missing the hardcoded version")
}

fn update_cargo_version(content: &str, version: &str) -> Result<String> {
    let mut document = content
        .parse::<DocumentMut>()
        .context("parse workspace Cargo.toml")?;
    if document["workspace"]["package"]["version"]
        .as_str()
        .is_none()
    {
        bail!("Cargo.toml is missing workspace.package.version");
    }
    document["workspace"]["package"]["version"] = value(version);
    Ok(document.to_string())
}

fn update_npm_version(content: &str, version: &str) -> Result<String> {
    replace_quoted_value_after(content, "\"version\":", version)
        .context("npm package.json is missing version")
}

const INTERNAL_CRATES: &[&str] = &[
    "felrax-core",
    "felrax-egui",
    "felrax-network-engine",
    "felrax-network-plugin",
    "felrax-desktop-sdk",
];

fn update_internal_dependency_versions(content: &str, version: &str) -> Result<String> {
    let mut updated = String::with_capacity(content.len());
    for line in content.split_inclusive('\n') {
        let trimmed = line.trim_start();
        let is_internal_path_dependency = INTERNAL_CRATES
            .iter()
            .any(|name| trimmed.starts_with(&format!("{name} =")) && trimmed.contains("path ="));

        if !is_internal_path_dependency {
            updated.push_str(line);
            continue;
        }

        let Some(version_start) = line.find("version = \"") else {
            bail!(
                "internal path dependency is missing a version: {}",
                line.trim()
            );
        };
        let value_start = version_start + "version = \"".len();
        let value_end = value_start
            + line[value_start..]
                .find('"')
                .context("unterminated internal dependency version")?;
        updated.push_str(&line[..value_start]);
        updated.push_str(version);
        updated.push_str(&line[value_end..]);
    }
    if !content.ends_with('\n') && updated.ends_with('\n') {
        updated.pop();
    }
    Ok(updated)
}

fn internal_dependency_versions(content: &str) -> Vec<&str> {
    content
        .lines()
        .filter_map(|line| {
            let trimmed = line.trim_start();
            let is_internal_path_dependency = INTERNAL_CRATES.iter().any(|name| {
                trimmed.starts_with(&format!("{name} =")) && trimmed.contains("path =")
            });
            if !is_internal_path_dependency {
                return None;
            }
            let start = line.find("version = \"")? + "version = \"".len();
            let end = start + line[start..].find('"')?;
            Some(&line[start..end])
        })
        .collect()
}

fn update_gradle_version(content: &str, version: &str) -> Result<String> {
    replace_quoted_value_after(content, "version =", version)
        .context("Gradle build is missing the hardcoded version")
}

fn quoted_value_after<'a>(content: &'a str, marker: &str) -> Option<&'a str> {
    let tail = content.split_once(marker)?.1.trim_start();
    let tail = tail.strip_prefix('"')?;
    Some(tail.split_once('"')?.0)
}

fn replace_quoted_value_after(content: &str, marker: &str, replacement: &str) -> Option<String> {
    let marker_start = content.find(marker)?;
    let after_marker = marker_start + marker.len();
    let quote_start = after_marker + content[after_marker..].find('"')?;
    let value_start = quote_start + 1;
    let value_end = value_start + content[value_start..].find('"')?;
    let mut updated = String::with_capacity(content.len() + replacement.len());
    updated.push_str(&content[..value_start]);
    updated.push_str(replacement);
    updated.push_str(&content[value_end..]);
    Some(updated)
}

#[cfg(test)]
mod tests {
    use super::{
        update_cargo_version, update_gradle_version, update_npm_version, validate_version,
    };
    #[test]
    fn updates_each_manifest_without_reformatting_json_or_gradle() {
        let cargo = "[workspace.package]\nversion = \"0.1.0-beta1\"\nedition = \"2024\"\n";
        let npm = "{\n  \"name\": \"@felrax/sdk\",\n  \"version\": \"0.1.0-beta1\",\n  \"private\": false\n}\n";
        let gradle = "version = \"0.1.0-beta1\"\n";

        assert!(
            update_cargo_version(cargo, "0.1.0-rc1")
                .unwrap()
                .contains("version = \"0.1.0-rc1\"")
        );
        assert_eq!(
            update_npm_version(npm, "0.1.0-rc1").unwrap(),
            npm.replace("0.1.0-beta1", "0.1.0-rc1")
        );
        assert_eq!(
            update_gradle_version(gradle, "0.1.0-rc1").unwrap(),
            gradle.replace("0.1.0-beta1", "0.1.0-rc1")
        );
    }

    #[test]
    fn rejects_invalid_or_build_metadata_versions() {
        assert!(validate_version("0.1").is_err());
        assert!(validate_version("0.1.0+local").is_err());
        assert!(validate_version("0.1.0-beta1").is_ok());
        assert!(validate_version("0.1.0-rc1").is_ok());
    }
}

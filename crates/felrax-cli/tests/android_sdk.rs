//! Exercise the real CLI against a Gradle wrapper stub without an Android SDK.
#![cfg(unix)]

use std::{fs, process::Command};

#[test]
fn android_sdk_profiles_use_separate_tasks_and_outputs() {
    let root = std::env::temp_dir().join(format!("felrax-sdk-test-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let android = root.join("android");
    fs::create_dir(&android).unwrap();
    fs::create_dir(root.join("desktop")).unwrap();
    fs::write(
        root.join("Cargo.toml"),
        "[workspace.package]\nversion = \"1.0.0\"\n",
    )
    .unwrap();
    fs::write(
        android.join("gradlew"),
        r#"#!/bin/sh
set -eu
echo "$@" > tasks
for task in "$@"; do
    case "$task" in
        :*:assembleDebug)
            module=$(echo "$task" | cut -d: -f2)
            dir="$module/build/outputs/aar"
            mkdir -p "$dir"
            touch "$dir/$module-debug.aar" ;;
        publishAndroidPluginSdk)
            dir=build/repository/ee/felrax/felrax-android-plugin-api/1.0.0
            mkdir -p "$dir"
            touch "$dir/felrax-android-plugin-api-1.0.0.aar" ;;
        *) exit 1 ;;
    esac
done
"#,
    )
    .unwrap();

    let run = |flags: &[&str]| {
        let output = Command::new(env!("CARGO_BIN_EXE_felrax-cli"))
            .env("FELRAX_WORKSPACE", &root)
            .env("XDG_CONFIG_HOME", &root)
            .args(["build", "android"])
            .args(flags)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        fs::read_to_string(android.join("tasks"))
            .unwrap()
            .trim()
            .to_owned()
    };
    assert_eq!(run(&["--debug", "--plugin"]), ":sdk:assembleDebug");
    let full = run(&["--debug", "--full"]);
    assert!(full.contains(":runtime:assembleDebug"));
    assert!(full.contains(":native-sdk:assembleDebug"));
    assert_eq!(run(&["--debug", "--all"]), full);
    assert!(!android.join("build/repository").exists());
    assert_eq!(run(&["--release", "--plugin"]), "publishAndroidPluginSdk");
    assert_eq!(run(&["--plugin"]), "publishAndroidPluginSdk");
    fs::remove_dir_all(root).unwrap();
}

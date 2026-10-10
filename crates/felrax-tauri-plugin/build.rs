use std::{
    env, fs, io,
    path::{Path, PathBuf},
    time::Duration,
};

fn main() {
    println!("cargo:rerun-if-env-changed=FELRAX_DESKTOP_SDK_DIR");
    println!("cargo:rerun-if-env-changed=FELRAX_SDK_ZIP");
    println!("cargo:rerun-if-env-changed=FELRAX_SDK_URL");
    println!("cargo:rerun-if-env-changed=FELRAX_REPOSITORY_USERNAME");
    println!("cargo:rerun-if-env-changed=FELRAX_REPOSITORY_PASSWORD");
    println!("cargo:rerun-if-env-changed=FELRAX_REPOSITORY_TOKEN");

    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let target_env = env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    let target = env::var("TARGET").unwrap_or_default();
    let (zip_platform, link_library_name, runtime_library_name) = match target.as_str() {
        "x86_64-pc-windows-gnu" => (
            target.as_str(),
            "libfelrax_desktop_sdk.dll.a",
            "felrax_desktop_sdk.dll",
        ),
        "x86_64-pc-windows-msvc" | "aarch64-pc-windows-msvc" => (
            target.as_str(),
            "felrax_desktop_sdk.dll.lib",
            "felrax_desktop_sdk.dll",
        ),
        "x86_64-unknown-linux-gnu" | "aarch64-unknown-linux-gnu" => (
            target.as_str(),
            "libfelrax_desktop_sdk.so",
            "libfelrax_desktop_sdk.so",
        ),
        _ => panic!(
            "felrax-tauri-plugin does not support target {target}; supported targets are x86_64/aarch64 Linux GNU, x86_64 Windows GNU, and x86_64/aarch64 Windows MSVC"
        ),
    };

    let out_dir = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR is set by Cargo"));
    let sdk_dir = sdk_directory(&out_dir, zip_platform);
    let link_library = sdk_dir.join(link_library_name);
    if !link_library.is_file() {
        panic!(
            "Felrax Desktop SDK link library not found for target {zip_platform}: {}",
            link_library.display(),
        );
    }

    println!("cargo:rerun-if-changed={}", link_library.display());
    let runtime_library = sdk_dir.join(runtime_library_name);
    if !runtime_library.is_file() {
        panic!(
            "Felrax Desktop SDK runtime library not found for target {zip_platform}: {}",
            runtime_library.display()
        );
    }
    let staged_link_library = if target_os == "windows" && target_env == "msvc" {
        out_dir.join("felrax_desktop_sdk.lib")
    } else {
        out_dir.join(link_library_name)
    };
    fs::copy(&link_library, &staged_link_library)
        .unwrap_or_else(|error| panic!("unable to stage Felrax SDK import library: {error}"));
    let staged_runtime_library = out_dir.join(runtime_library_name);
    fs::copy(&runtime_library, &staged_runtime_library)
        .unwrap_or_else(|error| panic!("unable to stage Felrax SDK runtime library: {error}"));
    if let Ok(profile) = env::var("PROFILE") {
        if let Some(profile_dir) = out_dir
            .ancestors()
            .find(|path| path.file_name().and_then(|name| name.to_str()) == Some(profile.as_str()))
        {
            let runtime_destination = profile_dir.join(runtime_library_name);
            fs::copy(&runtime_library, &runtime_destination).unwrap_or_else(|error| {
                panic!(
                    "unable to stage Felrax SDK runtime library next to the application: {error}"
                )
            });
        }
    }
    println!("cargo:rerun-if-changed={}", runtime_library.display());
    println!("cargo:rustc-link-search=native={}", out_dir.display());
    println!("cargo:rustc-link-lib=dylib=felrax_desktop_sdk");
}

fn sdk_directory(out_dir: &Path, zip_platform: &str) -> PathBuf {
    if let Some(path) = env::var_os("FELRAX_DESKTOP_SDK_DIR") {
        let sdk_dir = PathBuf::from(path);
        let version = fs::read_to_string(sdk_dir.join("VERSION")).unwrap_or_else(|error| {
            panic!(
                "Felrax Desktop SDK is not prepared at {}: {error}. Run the companion asset preparation step before starting Tauri.",
                sdk_dir.display()
            )
        });
        if version.trim() != env!("CARGO_PKG_VERSION") {
            panic!(
                "SDK version {} in {} does not match plugin version {}",
                version.trim(),
                sdk_dir.display(),
                env!("CARGO_PKG_VERSION")
            );
        }
        return sdk_dir;
    }

    if let Some(path) = env::var_os("FELRAX_SDK_ZIP") {
        return sdk_directory_from_zip(out_dir, Path::new(&path), zip_platform);
    }

    if let Ok(url) = env::var("FELRAX_SDK_URL") {
        return sdk_directory_from_url(out_dir, &url, zip_platform);
    }

    if let Some(path) = local_sdk_directory(zip_platform) {
        println!(
            "cargo:warning=Using local Felrax Desktop SDK directory: {}",
            path.display()
        );
        println!("cargo:rerun-if-changed={}", path.display());
        return path;
    }

    if let Some(path) = local_sdk_zip() {
        println!(
            "cargo:warning=Using local assembled Felrax SDK ZIP: {}",
            path.display()
        );
        println!("cargo:rerun-if-changed={}", path.display());
        return sdk_directory_from_zip(out_dir, &path, zip_platform);
    }

    if env::var_os("CARGO_FEATURE_REMOTE_SDK").is_some() {
        panic!(
            "remote-sdk is enabled, but FELRAX_SDK_URL is not set; \
             use a local SDK or provide the repository's SDK artifact URL"
        );
    }

    panic!(
        "Felrax Desktop SDK was not found locally. Build it with `felrax build desktop` or \
         prepare the application's native SDK assets, or set FELRAX_DESKTOP_SDK_DIR/FELRAX_SDK_ZIP. For a remote build, set \
         FELRAX_SDK_URL and enable the remote-sdk feature."
    );
}

fn sdk_directory_from_url(out_dir: &Path, url: &str, platform: &str) -> PathBuf {
    let archive_path = out_dir.join("felrax-sdk-from-url.zip");
    let marker_path = out_dir.join("felrax-sdk-from-url.url");
    let cached_url = fs::read_to_string(&marker_path).ok();
    if cached_url.as_deref() != Some(url) || !archive_path.is_file() {
        println!("cargo:warning=Downloading Felrax SDK ZIP from {url}");
        let client = reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(300))
            .build()
            .expect("create HTTP client");
        let mut request = client.get(url);
        if let Ok(token) = env::var("FELRAX_REPOSITORY_TOKEN") {
            request = request.bearer_auth(token);
        } else if let (Ok(username), Ok(password)) = (
            env::var("FELRAX_REPOSITORY_USERNAME"),
            env::var("FELRAX_REPOSITORY_PASSWORD"),
        ) {
            request = request.basic_auth(username, Some(password));
        }
        let response = request
            .send()
            .unwrap_or_else(|error| panic!("download SDK from {url}: {error}"))
            .error_for_status()
            .unwrap_or_else(|error| panic!("download SDK from {url}: {error}"));
        let bytes = response
            .bytes()
            .unwrap_or_else(|error| panic!("read SDK archive from {url}: {error}"));
        fs::write(&archive_path, &bytes).unwrap_or_else(|error| {
            panic!("write SDK archive {}: {error}", archive_path.display())
        });
        fs::write(&marker_path, url).unwrap_or_else(|error| {
            panic!("write SDK URL marker {}: {error}", marker_path.display())
        });
    }
    println!("cargo:rerun-if-changed={}", marker_path.display());
    sdk_directory_from_zip(out_dir, &archive_path, platform)
}

fn local_sdk_zip() -> Option<PathBuf> {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let target_dir = manifest_dir.join("../../target");
    [
        format!("felrax-desktop-sdk-{}-final.zip", env!("CARGO_PKG_VERSION")),
        format!("felrax-sdk-{}-final.zip", env!("CARGO_PKG_VERSION")),
    ]
    .into_iter()
    .map(|archive_name| target_dir.join(archive_name))
    .find(|candidate| candidate.is_file())
}

fn local_sdk_directory(zip_platform: &str) -> Option<PathBuf> {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let target_dir = manifest_dir.join("../../target");
    let version = env!("CARGO_PKG_VERSION");
    [
        target_dir
            .join("felrax-dist/desktop")
            .join(zip_platform)
            .join("full"),
        target_dir
            .join(version)
            .join("desktop")
            .join(zip_platform)
            .join("full"),
    ]
    .into_iter()
    .find(|candidate| {
        candidate.join("VERSION").is_file()
            && fs::read_to_string(candidate.join("VERSION"))
                .is_ok_and(|found| found.trim() == version)
    })
}

fn sdk_directory_from_zip(out_dir: &Path, archive_path: &Path, platform: &str) -> PathBuf {
    if !archive_path.is_file() {
        panic!(
            "FELRAX_SDK_ZIP does not point to a file: {}",
            archive_path.display()
        );
    }

    let sdk_dir = out_dir.join("felrax-desktop-sdk-from-zip");
    fs::create_dir_all(&sdk_dir).expect("create SDK ZIP extraction directory");
    let file = fs::File::open(archive_path)
        .unwrap_or_else(|error| panic!("open SDK ZIP {}: {error}", archive_path.display()));
    let mut archive = zip::ZipArchive::new(file)
        .unwrap_or_else(|error| panic!("invalid SDK ZIP {}: {error}", archive_path.display()));
    let suffix = format!("/desktop/{platform}/full/");
    let wanted = [
        "VERSION",
        "felrax_sdk.h",
        "libfelrax_desktop_sdk.so",
        "felrax_desktop_sdk.dll",
        "felrax_desktop_sdk.dll.lib",
        "libfelrax_desktop_sdk.dll.a",
    ];
    let mut found = [false; 6];

    for index in 0..archive.len() {
        let mut entry = archive
            .by_index(index)
            .unwrap_or_else(|error| panic!("read SDK ZIP entry: {error}"));
        let name = entry.name().to_owned();
        let Some(prefix_index) = name.find(&suffix) else {
            continue;
        };
        let file_name = &name[prefix_index + suffix.len()..];
        let Some(position) = wanted.iter().position(|candidate| *candidate == file_name) else {
            continue;
        };
        let destination = sdk_dir.join(file_name);
        let mut output = fs::File::create(&destination)
            .unwrap_or_else(|error| panic!("create {}: {error}", destination.display()));
        io::copy(&mut entry, &mut output)
            .unwrap_or_else(|error| panic!("extract {}: {error}", name));
        found[position] = true;
    }

    if !found[0] {
        panic!("SDK ZIP is missing VERSION for desktop platform {platform}");
    }
    let actual_version = fs::read_to_string(sdk_dir.join("VERSION"))
        .unwrap_or_else(|error| panic!("read extracted SDK VERSION: {error}"));
    if actual_version.trim() != env!("CARGO_PKG_VERSION") {
        panic!(
            "SDK ZIP version {} does not match plugin version {}",
            actual_version.trim(),
            env!("CARGO_PKG_VERSION")
        );
    }
    sdk_dir
}

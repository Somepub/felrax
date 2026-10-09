use std::{
    env, fs,
    io::{self, Cursor},
    path::{Path, PathBuf},
    time::Duration,
};

const BINARY_REPOSITORY: &str = "Somepub/felrax-desktop-sdk-binaries";
const NEXUS_REPOSITORY: &str = "https://nexus.wayren.ee/repository/felrax";
const NEXUS_ARTIFACT: &str = "felrax-desktop-sdk";

fn main() {
    println!("cargo:rerun-if-env-changed=FELRAX_DESKTOP_SDK_DIR");
    println!("cargo:rerun-if-env-changed=FELRAX_SDK_ZIP");
    println!("cargo:rerun-if-env-changed=FELRAX_SDK_URL");
    println!("cargo:rerun-if-env-changed=FELRAX_NEXUS_USERNAME");
    println!("cargo:rerun-if-env-changed=FELRAX_NEXUS_PASSWORD");

    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let target_arch = env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
    if target_arch != "x86_64" {
        panic!("felrax-tauri-plugin currently supports x86_64 only, not {target_arch}");
    }
    let (asset_platform, zip_platform, library_name) = match target_os.as_str() {
        "windows" => (
            "windows-x86_64",
            "x86_64-pc-windows-msvc",
            "felrax_desktop_sdk.dll.lib",
        ),
        "linux" => (
            "linux-x86_64",
            "x86_64-unknown-linux-gnu",
            "libfelrax_desktop_sdk.so",
        ),
        other => panic!("felrax-tauri-plugin does not support target OS {other}"),
    };

    let out_dir = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR is set by Cargo"));
    let sdk_dir = sdk_directory(&out_dir, asset_platform, zip_platform);
    let link_library = sdk_dir.join(library_name);
    if !link_library.is_file() {
        panic!(
            "Felrax Desktop SDK link library not found: {}",
            link_library.display()
        );
    }

    println!("cargo:rerun-if-changed={}", link_library.display());
    let link_dir = if target_os == "windows" {
        // Cargo/rustc asks MSVC for `felrax_desktop_sdk.lib`, while the SDK
        // distribution names its import library `felrax_desktop_sdk.dll.lib`.
        fs::copy(&link_library, out_dir.join("felrax_desktop_sdk.lib"))
            .unwrap_or_else(|error| panic!("unable to stage Felrax SDK import library: {error}"));
        let runtime_library = sdk_dir.join("felrax_desktop_sdk.dll");
        if !runtime_library.is_file() {
            panic!(
                "Felrax Desktop SDK runtime DLL not found: {}",
                runtime_library.display()
            );
        }
        fs::copy(&runtime_library, out_dir.join("felrax_desktop_sdk.dll"))
            .unwrap_or_else(|error| panic!("unable to stage Felrax SDK runtime DLL: {error}"));
        println!("cargo:rerun-if-changed={}", runtime_library.display());
        out_dir
    } else {
        let runtime_library = sdk_dir.join("libfelrax_desktop_sdk.so");
        println!("cargo:rerun-if-changed={}", runtime_library.display());
        fs::copy(&runtime_library, out_dir.join("libfelrax_desktop_sdk.so"))
            .unwrap_or_else(|error| panic!("unable to stage Felrax SDK shared library: {error}"));
        out_dir
    };
    println!("cargo:rustc-link-search=native={}", link_dir.display());
    println!("cargo:rustc-link-lib=dylib=felrax_desktop_sdk");
}

fn sdk_directory(out_dir: &Path, platform: &str, zip_platform: &str) -> PathBuf {
    if let Some(path) = env::var_os("FELRAX_DESKTOP_SDK_DIR") {
        let sdk_dir = PathBuf::from(path);
        let version = fs::read_to_string(sdk_dir.join("VERSION"))
            .unwrap_or_else(|error| panic!("read SDK VERSION from {}: {error}", sdk_dir.display()));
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

    if env::var_os("CARGO_FEATURE_NEXUS_SDK").is_some() {
        let version = env!("CARGO_PKG_VERSION");
        let url = env::var("FELRAX_SDK_URL").unwrap_or_else(|_| {
            format!(
                "{NEXUS_REPOSITORY}/ee/felrax/{NEXUS_ARTIFACT}/{version}/{NEXUS_ARTIFACT}-{version}-final.zip"
            )
        });
        return sdk_directory_from_url(out_dir, &url, zip_platform);
    }

    // When this crate is used from the Felrax checkout, prefer the assembled
    // SDK archive next to the workspace. This keeps consumers independent of
    // Cargo config files while still making the SDK ZIP the single local
    // distribution artifact.
    if let Some(path) = local_sdk_zip() {
        println!(
            "cargo:warning=Using local assembled Felrax SDK ZIP: {}",
            path.display()
        );
        println!("cargo:rerun-if-changed={}", path.display());
        return sdk_directory_from_zip(out_dir, &path, zip_platform);
    }

    let sdk_dir = out_dir.join("felrax-desktop-sdk");
    let wanted_version = env!("CARGO_PKG_VERSION");
    let version_file = sdk_dir.join("VERSION");
    if fs::read_to_string(&version_file)
        .map(|version| version.trim() == wanted_version)
        .unwrap_or(false)
    {
        return sdk_dir;
    }

    fs::create_dir_all(&sdk_dir).expect("create SDK download directory");
    let archive_name = format!("felrax-desktop-sdk-{wanted_version}-{platform}.zip");
    let url = format!(
        "https://github.com/{BINARY_REPOSITORY}/releases/download/v{wanted_version}/{archive_name}"
    );
    println!("cargo:warning=Downloading Felrax native SDK {wanted_version} for {platform}");
    let response = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(300))
        .build()
        .expect("create HTTP client")
        .get(&url)
        .send()
        .unwrap_or_else(|error| panic!("download SDK from {url}: {error}"))
        .error_for_status()
        .unwrap_or_else(|error| panic!("download SDK from {url}: {error}"));
    let bytes = response
        .bytes()
        .unwrap_or_else(|error| panic!("read SDK archive from {url}: {error}"));
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes))
        .unwrap_or_else(|error| panic!("invalid SDK archive {archive_name}: {error}"));
    for index in 0..archive.len() {
        let mut entry = archive
            .by_index(index)
            .unwrap_or_else(|error| panic!("read SDK archive entry: {error}"));
        let entry_path = PathBuf::from(entry.name());
        if entry_path.components().count() != 1 {
            panic!("unsafe path in SDK archive: {}", entry.name());
        }
        let name = entry_path
            .file_name()
            .expect("archive entry is a filename")
            .to_owned();
        let destination = sdk_dir.join(name);
        let mut output = fs::File::create(&destination)
            .unwrap_or_else(|error| panic!("create {}: {error}", destination.display()));
        io::copy(&mut entry, &mut output)
            .unwrap_or_else(|error| panic!("extract {}: {error}", destination.display()));
    }

    let actual_version = fs::read_to_string(&version_file)
        .unwrap_or_else(|error| panic!("SDK archive is missing VERSION: {error}"));
    if actual_version.trim() != wanted_version {
        panic!(
            "SDK archive version {} does not match plugin version {wanted_version}",
            actual_version.trim()
        );
    }
    sdk_dir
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
        if let (Ok(username), Ok(password)) = (
            env::var("FELRAX_NEXUS_USERNAME"),
            env::var("FELRAX_NEXUS_PASSWORD"),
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
    ];
    let mut found = [false; 5];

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

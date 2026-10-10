# Felrax Tauri plugin

This crate provides the Rust/Tauri wrapper for the native Felrax Desktop SDK.
The native SDK is a separate platform-specific shared library.

## Local builds

Local SDKs are the default. Build the SDK first with:

```bash
felrax build desktop --release
```

When this crate is used from the Felrax workspace, the build script finds the
matching staged SDK automatically. For another local checkout, set the exact
platform directory explicitly:

```bash
export FELRAX_DESKTOP_SDK_DIR=/path/to/desktop/x86_64-unknown-linux-gnu/full
cargo tauri dev
```

For ARM64, use `aarch64-unknown-linux-gnu` on Linux or
`aarch64-pc-windows-msvc` on Windows.

An assembled SDK ZIP can also be selected explicitly:

```bash
export FELRAX_SDK_ZIP=/path/to/felrax-desktop-sdk-0.1.0.zip
```

The build script never contacts a remote repository unless a URL is explicitly
provided. For a remote consumer build, enable `remote-sdk` and set:

```bash
export FELRAX_SDK_URL=https://packages.example.invalid/ee/felrax/felrax-desktop-sdk/0.1.0/felrax-desktop-sdk-0.1.0.zip
```

Use `FELRAX_REPOSITORY_TOKEN` for bearer authentication, or
`FELRAX_REPOSITORY_USERNAME` and `FELRAX_REPOSITORY_PASSWORD` for basic
authentication.

## Native files

Windows MSVC builds require both `felrax_desktop_sdk.dll.lib` and
`felrax_desktop_sdk.dll`. Windows GNU builds require
`libfelrax_desktop_sdk.dll.a` and `felrax_desktop_sdk.dll`. Linux builds
require `libfelrax_desktop_sdk.so`. The same file layout is used for x86_64
and ARM64; the files must be built for the selected target architecture.
The build script stages the matching runtime library under Cargo's build
directory and links the Rust wrapper to it. Packaged applications must include
the runtime library in their Tauri bundle.

The native SDK and this plugin must use the same Felrax release version.

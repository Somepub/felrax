# Felrax Tauri plugin

This crate links to the prebuilt Felrax Desktop SDK. It does not compile the
Felrax SDK Rust sources and does not pull in the Galileo source submodule. On
first build, it downloads the matching public binary release for the target
platform and stages the runtime library under Cargo's build directory.

## Build and link

Normally no SDK setup is needed. Builds download the SDK version matching the
plugin crate from the public
[`felrax-desktop-sdk-binaries` releases](https://github.com/Somepub/felrax-desktop-sdk-binaries/releases).
For offline builds or a locally built SDK, set `FELRAX_DESKTOP_SDK_DIR` to its
`desktop/<platform>/full` directory before building:

```powershell
$env:FELRAX_DESKTOP_SDK_DIR = 'C:\path\to\felrax\desktop\windows\full'
cargo tauri build
```

```bash
export FELRAX_DESKTOP_SDK_DIR=/path/to/felrax/desktop/linux/full
cargo tauri build
```

Windows builds require both `felrax_desktop_sdk.dll.lib` and
`felrax_desktop_sdk.dll`; Linux builds require `libfelrax_desktop_sdk.so`.
The build script links to the import/shared library and stages the runtime
DLL/SO alongside Cargo's build outputs so local Cargo runs can load it. For
packaged applications, ensure the Tauri bundle includes the matching runtime
library so the operating-system loader can find it after installation.

The native SDK and this plugin must have matching ABI versions. Use the same
Felrax release version for both. Features such as `mls` and `transport-only`
must also match the capabilities compiled into that native SDK binary.

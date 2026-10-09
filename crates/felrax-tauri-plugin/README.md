# Felrax Tauri plugin

This crate links to the prebuilt Felrax Desktop SDK. It does not compile the
Felrax SDK Rust sources and does not pull in the Galileo source submodule. On
first build, it downloads the matching public binary release for the target
platform and stages the runtime library under Cargo's build directory.

## Build and link

The `nexus-sdk` feature downloads the SDK version matching the plugin crate from
the Nexus Maven ZIP artifact at
`https://nexus.wayren.ee/repository/felrax/ee/felrax/felrax-sdk/<version>/felrax-sdk-<version>-final.zip`.
The desktop companion enables this feature by default. Override the URL with
`FELRAX_SDK_URL`; private Nexus repositories may also use
`FELRAX_NEXUS_USERNAME` and `FELRAX_NEXUS_PASSWORD`.

Without `nexus-sdk`, builds download the SDK version matching the plugin crate
from the public
[`felrax-desktop-sdk-binaries` releases](https://github.com/Somepub/felrax-desktop-sdk-binaries/releases).
When this crate is used without `nexus-sdk` as a path dependency from a Felrax
checkout, the build script automatically uses
`target/felrax-sdk-<version>-final.zip` when that assembled archive exists, so a
consumer does not need a `.cargo/config.toml` file.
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

To test the complete assembled SDK ZIP locally, set `FELRAX_SDK_ZIP`. This
explicit override takes precedence over Nexus and the public release download.
The build
script extracts only the matching desktop platform from the archive:

```bash
export FELRAX_SDK_ZIP=/path/to/felrax-sdk-0.1.0-beta2-final.zip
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

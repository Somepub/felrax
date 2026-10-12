# Felrax Tauri plugin

This crate is the public Tauri bridge for the private Felrax Desktop SDK. The
Felrax runtime, egui UI, map renderer, and wgpu state remain inside the
target-specific `libfelrax_desktop_sdk.so` or `felrax_desktop_sdk.dll`.

Before compiling the consuming application, stage the matching SDK directory
and set `FELRAX_DESKTOP_SDK_DIR` to either the target's `full` directory or the
asset root containing `<target>/full`. For example:

```bash
export FELRAX_DESKTOP_SDK_DIR="$PWD/assets/common/felrax/lib"
```

When the assets are under that standard path, the build script also discovers
them automatically by walking up from the Cargo workspace. The variable is
only needed for a custom location.

The plugin validates the SDK version and stages the native library at build
time. At startup it loads the bundled native library and validates the C ABI.

The SDK owns all egui and wgpu objects. The plugin passes only opaque handles
and primitive C ABI values, so Rust egui/wgpu types never cross the dynamic
library boundary.

The SDK library is searched in this order:

1. `FELRAX_DESKTOP_SDK_LIBRARY`
2. `FELRAX_DESKTOP_SDK_DIR/<target-library>` or
   `FELRAX_DESKTOP_SDK_DIR/<target>/full/<target-library>`
3. the library staged by Cargo during development
4. the Tauri resource directory, including the target-specific `full`
   directory
5. the executable directory and its `resources/` directory

For a release build, the consuming application must bundle the matching
`.so`/`.dll` under its resources. No Felrax Rust source is required at runtime
and this crate does not download an SDK or contact a package repository.

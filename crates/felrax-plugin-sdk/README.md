# Felrax Plugin SDK

This is the plugin-only desktop SDK. It connects an external plugin to an already running Felrax
host and does not expose runtime ownership or native UI entry points.

```shell
felrax build desktop --release --plugin
```

The products are `felrax_plugin_sdk.dll`, `libfelrax_plugin_sdk.so`, or
`libfelrax_plugin_sdk.dylib` plus `include/felrax_plugin_sdk.h`.

Applications embedding the runtime and native UI use the full `felrax-desktop-sdk` product.

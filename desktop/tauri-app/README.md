# Felrax Desktop WebView

Run this native-runtime desktop frontend from the repository root:

```text
felrax start --webview
```

It embeds the same canvas bundle used by Android, while Rust owns the Felrax runtime, encrypted profile, local map cache, GPS, network monitor, and plugin host. Its profile and `webview` IPC endpoint are isolated from native Felrax Desktop, so both frontends can run as separate devices.

Start its development network plugin with:

```text
felrax plugin --webview
```

The reusable Tauri host integration lives in `crates/felrax-tauri-runtime`.

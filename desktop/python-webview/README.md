# Felrax Python WebView host

This is a third-party style desktop host: Python owns REST transport; the Felrax SDK DLL owns identity, groups, MLS, network events, and map state. The UI is the normal Felrax canvas in a native `pywebview` window.

Build the SDK and web canvas, then run it:

```powershell
cargo build -p felrax-desktop-sdk
npm --prefix web/felrax-web run build:hosted
$env:FELRAX_DESKTOP_SDK_LIBRARY = "$PWD\target\debug\felrax_desktop_sdk.dll"
python -m pip install -r examples/python-webview/requirements.txt
python examples/python-webview/main.py
```

`FELRAX_SERVER_URL` selects the REST endpoint. `FELRAX_DATA_DIR` selects this host's separate local identity and map storage.

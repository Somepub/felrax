# Felrax Web

The standalone browser app reads `public/felrax.config.json` at runtime. The file is copied to the root of the deployed app, so the server can be changed without rebuilding the WASM bundle.

```json
{
  "server": {
    "name": "Public Felrax Server",
    "endpoint": "https://public.felrax.app",
    "proxyPath": "/api"
  }
}
```

`endpoint` is the Felrax server origin shown in the app. `proxyPath` is a same-origin route; the web host must reverse-proxy it to that endpoint. For example, `/api/v1/live` must reach `https://public.felrax.app/v1/live`. The browser sends requests to the same-origin route, so the Felrax server does not need to enable CORS for the website.

If the app is deployed under a subpath such as `/webapp/`, place `felrax.config.json`, `favicon.ico`, `favicon.png`, and `service-worker.js` in that app's deployed root. The configured proxy route must also be available on the same origin.

For local Vite development, the proxy target defaults to `server.endpoint`. Set `FELRAX_DEV_SERVER` to override that target while keeping the configured same-origin route.

Browser notifications are optional. Enable them in Felrax Settings and allow them in the browser prompt. Alerts can appear while the app tab is open in the background. The app does not deliver notifications after the tab or browser is closed.

To prepare the download-site repository for deployment, run `scripts/release/prepare-webapp-deployment.sh` from the Felrax repository root. It builds the standalone WASM package and copies the web distribution into `felrax.app/public/webapp`. Rebuild the Felrax app container after preparing the files; the site serves the app at `/webapp/` and redirects `/webapp` to that trailing-slash URL.

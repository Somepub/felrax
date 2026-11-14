# Browser support

The browser build uses the same Felrax core and egui UI as the native builds. Browser capabilities are constrained by the browser security model; features that need raw sockets or operating-system file paths use browser storage or require a separate gateway.

Build the browser-only WASM package and run the app locally with:

```sh
felrax build wasm --fast --standalone
cd web/felrax-web
yarn dev --host 0.0.0.0 --port 7090
```

The standalone build uses the Felrax Server REST transport and does not bundle the native plugin bridge. `yarn build` creates the standalone browser deployment. `yarn build:hosted` builds the native-host WebView app and `<felrax-map>` element, which retain the host bridge.

## Browser data and identity

Each browser profile is stored in IndexedDB for the current origin. Firefox and Chrome keep separate databases, and different origins such as `https://felrax.app` and `http://localhost:7090` are separate as well. The browser does not share profile settings with the native app. Private browsing and storage clearing can remove local profile data.

Persisted record contents are encrypted with AES-256-GCM. WebCrypto is required; unavailable encryption, invalid ciphertext, or an unreadable profile stops persistent browser startup. Profiles are never loaded from localStorage or sessionStorage, and plaintext records are rejected. Existing plaintext data is not automatically imported or deleted.

The encryption key normally persists as a non-extractable CryptoKey. Browsers that cannot store CryptoKey objects use a random raw key in IndexedDB while still encrypting record contents. This provides automatic unlock, but does not protect against access to both the stored key and ciphertext or malicious code executing on the app's origin.

## Files and local map data

The browser file picker imports supported files without uploading them to Felrax Server:

- Images: AVIF, JPEG, PNG and WebP, up to 32 MiB. Imported images are converted into the map feature format.
- Offline tiles: MBTiles imports support raster tiles up to 128 MiB. PMTiles imports support raster and MVT vector tiles up to 4 GiB. Large PMTiles archives are encrypted in 8 MiB chunks in IndexedDB and read by byte range, so importing them does not copy the entire archive into WebAssembly memory. The 4 GiB limit is a file-size ceiling; actual storage depends on browser quota and available device storage. XYZ tile ZIP import is temporarily unavailable. Clearing site data removes imported archives.

Image file import works in the browser; camera capture is not wired to the map image tool.

## Location permission

Browser location uses the Geolocation API. The browser prompts for permission when location is enabled. The website must be served from HTTPS or a secure local origin such as `localhost`. Permission denial and unavailable location are shown in the location status card.

## Server connection and CORS

The browser app connects only to the public Felrax Server through the same-origin `/api` route. The public server card uses the same saved enable/disable setting as the native app; disabling it aborts REST requests and stops the browser network runtime. Production Caddy forwards that route to the server, and Vite proxies it during local development. Browser requests therefore do not need cross-origin permission.

Deploy the contents of `web/felrax-web/dist` under the app path without changing the relative `assets/` and `wasm/` directories. Serve the site over HTTPS and serve `.wasm` files with the `application/wasm` content type. If the site sets Content Security Policy, allow WebAssembly compilation and `connect-src 'self'` for the same-origin `/api` route.

For local browser development on port 7090, the Vite proxy targets `https://public.felrax.app`. To target a local server instead, run:

```sh
FELRAX_DEV_SERVER=http://127.0.0.1:8080 yarn dev --host 0.0.0.0 --port 7090
```

`FELRAX_ALLOWED_ORIGINS` remains relevant for other browser clients that connect directly to a server domain. Do not add wildcard origins to a public deployment.

## TAK network connection

Browser JavaScript cannot open raw TCP or UDP sockets to a TAK server. The TAK server tab is disabled in the browser build and explains this limitation; use a native Felrax app for TAK server setup and connections. The browser guide omits native-only TAK, video streaming, plugins, and server track-history controls. Map-source imports using ATAK XML/ZIP files remain available.

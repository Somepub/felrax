# Felrax Web

The browser uses the Felrax server list in its saved profile. The public relay is listed by default. Enable it or add another relay in **Plugins → Felrax Servers**. An HTTPS relay such as `https://public.felrax.app` connects directly to `wss://public.felrax.app/v1/ws`.

Serve the updated relay before serving this browser build. The relay's HTTP listener must receive WebSocket upgrades for `/v1/ws`. Add the web app's origin to the relay's `FELRAX_ALLOWED_ORIGINS` setting and allow its WebSocket URL in the site's `connect-src` policy if one is set. The site can be hosted on a static server without an API proxy.

For local development, run `pnpm dev` and add a local relay such as `http://localhost:8080` in the app. Set the relay's allowed origins to include `http://localhost:7090` when serving the app at that address.

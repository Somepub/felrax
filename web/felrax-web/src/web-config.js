const DEFAULT_SERVER = {
  name: "Public Felrax Server",
  endpoint: "https://public.felrax.app",
  proxyPath: "/api",
};

export async function loadFelraxWebConfig() {
  const configUrl = new URL("felrax.config.json", document.baseURI);
  const response = await fetch(configUrl, { cache: "no-store" });
  if (!response.ok) {
    throw new Error(`Unable to load web deployment config: HTTP ${response.status}`);
  }

  const config = await response.json();
  const server = { ...DEFAULT_SERVER, ...(config.server ?? {}) };
  if (typeof server.name !== "string" || !server.name.trim()) {
    throw new Error("Web config server.name must be a non-empty string");
  }
  let endpoint;
  try {
    endpoint = new URL(server.endpoint);
  } catch {
    throw new Error("Web config server.endpoint must be an HTTP(S) origin");
  }
  if (
    !["http:", "https:"].includes(endpoint.protocol) ||
    endpoint.username || endpoint.password || endpoint.search || endpoint.hash ||
    (endpoint.pathname !== "" && endpoint.pathname !== "/")
  ) {
    throw new Error("Web config server.endpoint must be an HTTP(S) origin without credentials or a path");
  }
  if (
    typeof server.proxyPath !== "string" ||
    !/^\/[A-Za-z0-9_-]+(?:\/[A-Za-z0-9_-]+)*\/?$/.test(server.proxyPath)
  ) {
    throw new Error("Web config server.proxyPath must be a same-origin route such as /api");
  }

  server.name = server.name.trim();
  server.endpoint = endpoint.origin;
  server.proxyPath = server.proxyPath.replace(/\/+$/, "") || "/";
  return { server };
}

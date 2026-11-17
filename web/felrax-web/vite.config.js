import { defineConfig } from "vite";
import { readFileSync } from "node:fs";

const webConfig = JSON.parse(readFileSync(new URL("./public/felrax.config.json", import.meta.url), "utf8"));
const proxyPath = webConfig.server.proxyPath.replace(/\/+$/, "") || "/";
if (!/^\/[A-Za-z0-9_-]+(?:\/[A-Za-z0-9_-]+)*$/.test(proxyPath)) {
  throw new Error("felrax.config.json server.proxyPath must be a same-origin route such as /api");
}

export default defineConfig(({ mode }) => ({
  base: "./",
  define: { __FELRAX_HOSTED__: JSON.stringify(mode === "hosted") },
  build: { target: "chrome74" },
  server: {
    host: true,
    proxy: {
      [proxyPath]: {
        target: process.env.FELRAX_DEV_SERVER || webConfig.server.endpoint,
        changeOrigin: true,
        rewrite: path => path === proxyPath
          ? "/"
          : path.startsWith(`${proxyPath}/`)
            ? path.slice(proxyPath.length)
            : path,
      },
    },
  },
}));

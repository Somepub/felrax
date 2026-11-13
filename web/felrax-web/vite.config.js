import { defineConfig } from "vite";

export default defineConfig(({ mode }) => ({
  base: "./",
  define: { __FELRAX_HOSTED__: JSON.stringify(mode === "hosted") },
  build: { target: "chrome74" },
  server: {
    host: true,
    proxy: {
      "/api": {
        target: process.env.FELRAX_DEV_SERVER || "https://public.felrax.app",
        changeOrigin: true,
        rewrite: path => path.replace(/^\/api/, ""),
      },
    },
  },
}));

import { defineConfig } from "vite";

export default defineConfig({
  base: "./",
  build: { target: "chrome74" },
  server: { host: true },
});

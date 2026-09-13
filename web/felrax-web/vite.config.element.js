import { defineConfig } from "vite";
import { fileURLToPath } from "node:url";

export default defineConfig({
  base: "./",
  build: {
    target: "chrome72",
    emptyOutDir: false,
    lib: {
      entry: fileURLToPath(new URL("src/element.js", import.meta.url)),
      formats: ["es"],
      fileName: () => "felrax-map.js",
    },
    rollupOptions: {
      output: {
        entryFileNames: "assets/felrax-map.js",
        chunkFileNames: "assets/felrax-map-[name].js",
        assetFileNames: "assets/felrax-map-[name].[ext]",
      },
    },
  },
});

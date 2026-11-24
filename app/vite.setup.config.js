// Vite build of the Koda FX Setup UI (`src/setup`), served by the `tools/setup` Tauri app.
// It reuses the app's design system and translations through the `$lib` alias.
import { defineConfig } from "vite";
import { svelte, vitePreprocess } from "@sveltejs/vite-plugin-svelte";
import { fileURLToPath } from "node:url";

const DEV_PORT = 1431; // `build.devUrl` in tools/setup/tauri.conf.json

export default defineConfig({
  root: fileURLToPath(new URL("./src/setup", import.meta.url)),
  base: "./",
  plugins: [svelte({ configFile: false, preprocess: vitePreprocess() })],
  resolve: {
    alias: { $lib: fileURLToPath(new URL("./src/lib", import.meta.url)) },
  },
  clearScreen: false,
  server: { port: DEV_PORT, strictPort: true, host: "127.0.0.1" },
  build: {
    outDir: fileURLToPath(new URL("./build-setup", import.meta.url)),
    emptyOutDir: true,
  },
});

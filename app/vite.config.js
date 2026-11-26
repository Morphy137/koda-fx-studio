import { defineConfig } from "vite";
import { sveltekit } from "@sveltejs/kit/vite";
// @ts-expect-error type error without @types/node package
import process from "node:process";
const host = process.env.TAURI_DEV_HOST;

/**
 * The galleries under routes/dev are developer-only. SvelteKit cannot drop a route, so
 * production builds compile their pages as empty components and nothing they import ships.
 * @returns {import("vite").Plugin}
 */
function stripDevRoutes() {
  return {
    name: "koda-strip-dev-routes",
    apply: "build",
    enforce: "pre",
    load(id) {
      return id.includes("/src/routes/dev/") && id.endsWith("/+page.svelte") ? "" : null;
    },
  };
}

// https://vite.dev/config/
export default defineConfig(() => ({
  plugins: [stripDevRoutes(), sveltekit()],

  // Vite options tailored for Tauri development and only applied in `tauri dev` or `tauri build`
  //
  // 1. prevent Vite from obscuring rust errors
  clearScreen: false,
  // 2. tauri expects a fixed port, fail if that port is not available
  server: {
    port: 1420,
    strictPort: true,
    host: host || "127.0.0.1",
    hmr: host
      ? {
          protocol: "ws",
          host,
          port: 1421,
        }
      : undefined,
    watch: {
      // 3. tell Vite to ignore watching `src-tauri`
      ignored: ["**/src-tauri/**"],
    },
  },
}));

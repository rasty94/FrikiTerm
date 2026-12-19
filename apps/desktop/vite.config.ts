import { defineConfig } from "vitest/config";
import { svelte } from "@sveltejs/vite-plugin-svelte";
import pkg from "./package.json" with { type: "json" };

// Puerto fijo: tauri.conf.json apunta a devUrl.
export default defineConfig({
  plugins: [svelte()],
  test: { setupFiles: ["./src/lib/test-setup.ts"] },
  clearScreen: false,
  // Versión visible en Ajustes, sin IPC ni permisos extra.
  define: { __APP_VERSION__: JSON.stringify(pkg.version) },
  envPrefix: ["VITE_", "TAURI_ENV_*"],
  server: { port: 1420, strictPort: true, host: "127.0.0.1" },
  build: {
    target: process.env.TAURI_ENV_PLATFORM === "windows" ? "chrome105" : "safari15",
    minify: !process.env.TAURI_ENV_DEBUG,
    sourcemap: !!process.env.TAURI_ENV_DEBUG,
  },
});

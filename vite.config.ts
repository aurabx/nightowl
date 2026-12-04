import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";
import tailwindcss from "@tailwindcss/vite";

// Tauri loads the frontend from its devUrl. scripts/tauri.mjs and `make web`
// pick a free port and pass it here as NIGHTOWL_DEV_PORT. A bare `vite` run
// uses 5173. Mobile-host HMR routing is not needed yet — this app is macOS-only.
const DEFAULT_DEV_PORT = 5173;

// strictPort stays on: a port taken after the picker's check fails the run
// instead of silently moving the frontend away from Tauri's devUrl.
function devPort(): number {
  const raw = process.env.NIGHTOWL_DEV_PORT;
  if (raw === undefined) {
    return DEFAULT_DEV_PORT;
  }
  const port = Number(raw);
  if (!Number.isInteger(port) || port < 1 || port > 65535) {
    throw new Error(`NIGHTOWL_DEV_PORT must be a TCP port number, got "${raw}".`);
  }
  return port;
}

export default defineConfig({
  plugins: [react(), tailwindcss()],

  // Keep vite's output visible alongside tauri's logs.
  clearScreen: false,

  server: {
    port: devPort(),
    strictPort: true,
    watch: {
      // Don't trigger a frontend rebuild on Rust changes.
      ignored: ["**/src-tauri/**"],
    },
  },
});

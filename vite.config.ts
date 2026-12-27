/// <reference types="vitest/config" />
import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";
import { licenses } from "./scripts/licenses.mjs";

// @ts-expect-error process is a nodejs global
const host = process.env.TAURI_DEV_HOST;

export default defineConfig(async ({ command }) => ({
  plugins: [react(), licenses()],

  // Водитель окна (lib/e2e.ts) — в dev-сервере и в `tauri build --debug`. Во втором случае
  // vite build — production (import.meta.env.DEV не годится), но Tauri CLI передаёт TAURI_ENV_DEBUG
  define: {
    // @ts-expect-error process is a nodejs global
    __FAIRSAVE_E2E__: JSON.stringify(command === "serve" || process.env.TAURI_ENV_DEBUG === "true"),
  },

  // Для Tauri: не прятать ошибки Rust, фиксированный порт, src-tauri не смотреть
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
    host: host || false,
    hmr: host
      ? {
          protocol: "ws",
          host,
          port: 1421,
        }
      : undefined,
    watch: {
      ignored: ["**/src-tauri/**"],
    },
  },

  build: {
    // WebKit macOS 12.3 — самой старой, где окно работает (minimumSystemVersion)
    target: ["safari15.4", "chrome111"],
    // Окно грузится с диска, а не по сети: размер бандла не повод его дробить
    chunkSizeWarningLimit: 800,
  },

  test: {
    environment: "node",
    include: ["src/**/*.test.ts", "scripts/**/*.test.mjs"],
  },
}));

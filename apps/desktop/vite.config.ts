// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 EasyDroid contributors

import { resolve } from "node:path";
import process from "node:process";
import { defineConfig } from "vite";

const host = process.env.TAURI_DEV_HOST;
const debug = Boolean(process.env.TAURI_ENV_DEBUG);

export default defineConfig({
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
  envPrefix: ["VITE_", "TAURI_ENV_"],
  build: {
    target: "chrome105",
    minify: debug ? false : "esbuild",
    sourcemap: debug,
    rollupOptions: {
      input: {
        // The management window: devices, plugins, settings, about.
        main: resolve(__dirname, "index.html"),
        // The key overlay drawn over the emulator's own window. It hosts both
        // play mode (click-through hints) and the key-mapping editor.
        overlay: resolve(__dirname, "overlay.html"),
        // The floating key-mapping panel anchored to the device frame.
        panel: resolve(__dirname, "panel.html"),
        // Standalone first-run installer (MuMu-style setup wizard).
        setup: resolve(__dirname, "setup.html"),
        // The dedicated emulator window: hosts the embedded crosvm display
        // and the boot progress screen.
        emulator: resolve(__dirname, "emulator.html"),
      },
    },
  },
});

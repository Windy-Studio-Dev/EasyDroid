// SPDX-License-Identifier: GPL-2.0-or-later
// Copyright (c) 2026 EasyDroid contributors

import { invoke } from "@tauri-apps/api/core";
import type {
  AppConfig,
  AppInfo,
  DisplayResult,
  EmulatorStatus,
  ImageInstallResult,
  LogTail,
  PluginCatalog,
  PluginSession,
  ReportPayload,
  StartResult,
  TranslationInstallResult,
} from "./types";

export function isTauri(): boolean {
  return "__TAURI_INTERNALS__" in window;
}

export const api = {
  appInfo: () => invoke<AppInfo>("app_info"),
  refreshEnvironment: () => invoke<AppInfo>("refresh_environment"),
  saveConfig: (config: AppConfig) => invoke<AppConfig>("save_config", { config }),
  startEmulator: () => invoke<StartResult>("start_emulator"),
  stopEmulator: () => invoke<EmulatorStatus>("stop_emulator"),
  emulatorStatus: () => invoke<EmulatorStatus>("emulator_status"),
  tailLog: (kind: "qemu" | "serial", lines = 200) =>
    invoke<LogTail>("tail_log", { kind, lines }),
  listPlugins: () => invoke<PluginCatalog>("list_plugins"),
  installPlugin: (source: string, overwrite = false) =>
    invoke<PluginCatalog>("install_plugin", { source, overwrite }),
  setPluginEnabled: (id: string, enabled: boolean) =>
    invoke<PluginCatalog>("set_plugin_enabled", { id, enabled }),
  removePlugin: (id: string) => invoke<PluginCatalog>("remove_plugin", { id }),
  readTextFile: (path: string) => invoke<string>("read_text_file", { path }),
  pluginSession: (id: string) => invoke<PluginSession>("plugin_session", { id }),
  analyzeReport: (logText: string | null, logPath: string | null) =>
    invoke<ReportPayload>("analyze_report", { logText, logPath, meta: null }),
  installTranslationLayer: (params: {
    kind: string;
    archivePath?: string | null;
    url?: string | null;
    sha256?: string | null;
    acceptLicense: boolean;
  }) => invoke<TranslationInstallResult>("install_translation_layer", params),
  installSystemImages: (params: {
    archivePath?: string | null;
    url?: string | null;
    sha256?: string | null;
    acceptLicense: boolean;
  }) => invoke<ImageInstallResult>("install_system_images", params),
  bootstrap: () => invoke<{ installed: string[] }>("bootstrap_components"),
  openPath: (path: string) => invoke<void>("open_path", { path }),

  /* ------------------------------ Display ------------------------------ */

  /** Launch the emulator window (scrcpy when available, else QEMU's own). */
  openDisplay: () => invoke<DisplayResult>("open_display"),
  closeDisplay: () => invoke<DisplayResult>("close_display"),

  /* ------------------------------- scrcpy ------------------------------ */

  /** Download and unpack the pinned scrcpy release into the data directory. */
  installScrcpy: () => invoke<{ path: string; version: string | null }>(
    "install_scrcpy",
  ),

  /* -------------------------------- Input ------------------------------ */

  /**
   * Inject one gesture. Coordinates are 0..1 fractions of the emulator
   * surface; `kind` selects tap or swipe.
   */
  injectGesture: (params: {
    kind: "tap" | "swipe";
    x: number;
    y: number;
    x2?: number;
    y2?: number;
    durationMs?: number;
  }) => invoke<void>("inject_gesture", params),
  injectKey: (keycode: string) => invoke<void>("inject_key", { keycode }),
  adbReady: () => invoke<{ ready: boolean; message: string }>("adb_ready"),

  /* ------------------------------- Overlay ----------------------------- */

  /** Show the always-on-top key overlay over the emulator surface. */
  showKeyOverlay: (surface: {
    x: number;
    y: number;
    width: number;
    height: number;
  }) => invoke<{ visible: boolean; message: string }>("show_key_overlay", surface),
  moveKeyOverlay: (surface: {
    x: number;
    y: number;
    width: number;
    height: number;
  }) => invoke<void>("move_key_overlay", surface),
  hideKeyOverlay: () => invoke<void>("hide_key_overlay"),

  /** Switch the overlay between click-through play mode and edit mode. */
  setOverlayMode: (mode: "play" | "edit" | "hidden") =>
    invoke<string>("set_overlay_mode", { mode }),

  /** Open the MuMu-style floating key-mapping panel over the device window. */
  showKeyPanel: () =>
    invoke<{ visible: boolean; message: string }>("show_key_panel"),
  hideKeyPanel: () => invoke<void>("hide_key_panel"),

  /* --------------------------- Data location --------------------------- */

  /** Where the data directory is and how much room its volume has. */
  dataLocation: () => invoke<DataLocation>("data_location"),
  /** Copy the data directory to `target` and switch to it. */
  relocateDataDir: (target: string) =>
    invoke<DataLocation>("relocate_data_dir", { target }),
  /** Drop a relocation and go back to the default directory. */
  resetDataDir: () => invoke<DataLocation>("reset_data_dir"),
};

export interface DataLocation {
  root: string;
  defaultRoot: string;
  relocated: boolean;
  freeMb: number | null;
}

export function errorText(error: unknown): string {
  if (error instanceof Error) return error.message;
  if (typeof error === "string") return error;
  try {
    return JSON.stringify(error);
  } catch {
    return String(error);
  }
}

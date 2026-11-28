// SPDX-License-Identifier: MIT
// Copyright (c) 2026 EasyDroid contributors

import { invoke } from "@tauri-apps/api/core";
import type {
  AppConfig,
  AppInfo,
  EmulatorStatus,
  LogTail,
  PluginCatalog,
  PluginSession,
  ReportPayload,
  StartResult,
  ImageInstallResult,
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
  embedEmulator: () => invoke<{ embedded: boolean; message: string }>("embed_emulator"),
  resizeEmbed: (width: number, height: number) =>
    invoke<{ embedded: boolean; message: string }>("resize_embed", { width, height }),
  releaseEmbed: () => invoke<{ embedded: boolean; message: string }>("release_embed"),
  sendKey: (keycode: string, adbPort: number) =>
    invoke<void>("send_key", { keycode, adbPort }),
  openPath: (path: string) => invoke<void>("open_path", { path }),
};

export function errorText(error: unknown): string {
  if (error instanceof Error) return error.message;
  if (typeof error === "string") return error;
  try {
    return JSON.stringify(error);
  } catch {
    return String(error);
  }
}
// SPDX-License-Identifier: GPL-3.0-or-later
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
  InstanceInfo,
  PluginSession,
  VirtualizationStatus,
  UpdateInfo,
  EmbedResult,
  ReportPayload,
  StartResult,
  MemoryLimits,
  BootProgress,
  StorageInfo,
} from "./types";

export function isTauri(): boolean {
  return "__TAURI_INTERNALS__" in window;
}

export const api = {
  appInfo: () => invoke<AppInfo>("app_info"),
  memoryLimits: () => invoke<MemoryLimits>("memory_limits"),
  /** Current userdata size vs. configured size (for the auto-expand hint). */
  storageInfo: () => invoke<StorageInfo>("storage_info"),
  refreshEnvironment: () => invoke<AppInfo>("refresh_environment"),
  checkVirtualization: () => invoke<VirtualizationStatus>("check_virtualization"),
  enableVirtualization: () => invoke<VirtualizationStatus>("enable_virtualization"),
  restartComputer: () => invoke<void>("restart_computer"),
  checkForUpdate: () => invoke<UpdateInfo | null>("check_for_update"),
  openUrl: (url: string) => invoke<void>("open_url", { url }),
  attachEmulatorWindow: (pid?: number) =>
    invoke<EmbedResult>("attach_emulator_window", { pid }),
  embedEmulatorWindow: (top = 56, pid?: number, hidden = false) =>
    invoke<EmbedResult>("embed_emulator_window", { top, pid, hidden }),
  /** Show or hide the embedded guest window without detaching it. */
  setEmulatorVisible: (visible: boolean) =>
    invoke<void>("set_emulator_visible", { visible }),
  /** Boot progress from the guest boot-script milestones. */
  bootProgress: () => invoke<BootProgress>("boot_progress"),
  resizeEmulatorWindow: (top = 56) =>
    invoke<EmbedResult>("resize_emulator_window", { top }),
  emulatorEmbeddedState: () => invoke<boolean>("emulator_embedded_state"),
  detachEmulatorWindow: () => invoke<void>("detach_emulator_window"),
  saveConfig: (config: AppConfig) => invoke<AppConfig>("save_config", { config }),
  startEmulator: () => invoke<StartResult>("start_emulator"),
  stopEmulator: () => invoke<EmulatorStatus>("stop_emulator"),
  emulatorStatus: () => invoke<EmulatorStatus>("emulator_status"),
  startEmulatorInstance: (instanceId?: string, label?: string) =>
    invoke<StartResult>("start_emulator_instance", { instanceId, label }),
  stopEmulatorInstance: (instanceId?: string) =>
    invoke<EmulatorStatus>("stop_emulator_instance", { instanceId }),
  selectEmulatorInstance: (instanceId: string) =>
    invoke<void>("select_emulator_instance", { instanceId }),
  listEmulatorInstances: () => invoke<InstanceInfo[]>("list_emulator_instances"),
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
  installSystemImages: (params: {
    archivePath?: string | null;
    url?: string | null;
    sha256?: string | null;
    acceptLicense: boolean;
  }) => invoke<ImageInstallResult>("install_system_images", params),
  bootstrap: () => invoke<{ installed: string[] }>("bootstrap_components"),
  openPath: (path: string) => invoke<void>("open_path", { path }),
  openSetupWindow: () => invoke<void>("open_setup_window"),

  /* ------------------------------ Display ------------------------------ */

  /** Track the QEMU window with the key overlay. */
  openDisplay: () => invoke<DisplayResult>("open_display"),
  closeDisplay: () => invoke<DisplayResult>("close_display"),
  /** Open (or focus) the dedicated emulator window that embeds crosvm. */
  openEmulatorWindow: () => invoke<void>("open_emulator_window"),
  closeEmulatorWindow: () => invoke<void>("close_emulator_window"),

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
  /**
   * Send one host key to the guest through adb (`input keyevent/text`).
   * `key` is a `KeyboardEvent.key` for typed characters or a `KeyboardEvent.code`
   * for named keys; modifiers are "ctrl" | "shift" | "alt". Returns whether the
   * key was delivered (false = no guest counterpart, caller keeps default).
   */
  guestKey: (key: string, modifiers: string[] = []) =>
    invoke<boolean>("guest_key", { key, modifiers }),
  /** Pause/resume host hotkey handling while the UI captures a key or holds focus. */
  setKeyCapture: (active: boolean) => invoke<boolean>("set_key_capture", { active }),
  /** Give the embedded guest pane keyboard focus (or hand it back to the webview). */
  guestKeyboard: (active: boolean) => invoke<boolean>("guest_keyboard", { active }),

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

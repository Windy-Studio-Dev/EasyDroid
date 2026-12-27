// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 EasyDroid contributors

/**
 * The overlay window's page.
 *
 * It has two modes, and the host flips the window's click-through flag when the
 * mode changes:
 *
 * - **play**: draws the active scheme's hints over the device picture. The
 *   window is click-through, so the mouse reaches the emulator; key handling
 *   happens in the host's global hooks.
 * - **edit**: mounts the editor from `keymap-editor.ts`. The window now takes
 *   the mouse so controls can be dragged and right-click opens the palette.
 *
 * The page owns the key map while editing: it loads it once, applies every edit
 * locally (so the UI is instant), and writes it back through `save_config`.
 */

import { listen } from "@tauri-apps/api/event";
import { invoke } from "@tauri-apps/api/core";
import { api, errorText } from "./api";
import { applyStyle, loadPrefs } from "./prefs";
import { mountEditor, kindMeta } from "./keymap-editor";
import type { AppInfo, KeyBinding, KeyMapConfig } from "./types";

type Mode = "play" | "edit" | "hidden";

const root = document.querySelector<HTMLDivElement>("#root");
if (!root) throw new Error("missing #root");

let info: AppInfo | null = null;
let config: KeyMapConfig | null = null;
let mode: Mode = "play";
let unmountEditor: (() => void) | null = null;

/* ------------------------------- Helpers ------------------------------- */

function scheme() {
  if (!config) return undefined;
  return config.schemes.find((entry) => entry.id === config!.active) ?? config.schemes[0];
}

function applyTheme(): void {
  try {
    const saved = localStorage.getItem("easydroid.prefs");
    const theme = saved ? JSON.parse(saved).theme : "system";
    const resolved =
      theme === "light" || theme === "dark"
        ? theme
        : window.matchMedia("(prefers-color-scheme: dark)").matches
          ? "dark"
          : "light";
    document.documentElement.dataset.theme = resolved;
    applyStyle(loadPrefs().style);
  } catch {
    document.documentElement.dataset.theme = "dark";
  }
}

/* -------------------------------- Play --------------------------------- */

function renderPlay(): void {
  if (!root || !config) return;
  const active = scheme();
  root.innerHTML = "";

  const stage = document.createElement("div");
  stage.className = "stage";
  root.appendChild(stage);

  if (!config.showHints || !active) return;

  for (const binding of active.bindings) {
    stage.appendChild(hintElement(binding, config.hintOpacity));
  }
}

function hintElement(binding: KeyBinding, opacity: number): HTMLElement {
  const chip = document.createElement("div");
  chip.className = "chip";
  chip.style.left = `${binding.x}%`;
  chip.style.top = `${binding.y}%`;
  chip.style.transform = `translate(-50%, -50%) rotate(${binding.rotation}deg)`;
  chip.style.opacity = String(opacity);

  const region = regionSize(binding);
  if (region) {
    chip.classList.add("chip-region");
    chip.style.width = `${region.width}%`;
    chip.style.height = `${region.height}%`;
  }

  const key = document.createElement("span");
  key.className = "chip-key";
  key.textContent = binding.key || "—";

  const kind = document.createElement("span");
  kind.className = "chip-kind";
  kind.textContent = kindMeta(binding.kind).label;

  chip.append(key, kind);
  return chip;
}

function regionSize(
  binding: KeyBinding,
): { width: number; height: number } | null {
  const isRegion = ["aim", "dpad", "left_stick", "observe", "view_move"].includes(
    binding.kind,
  );
  if (!isRegion) return null;
  const fallback =
    binding.kind === "dpad" || binding.kind === "left_stick"
      ? binding.radius * 2
      : binding.axisX;
  const width = binding.width > 0 ? binding.width : fallback;
  const height =
    binding.height > 0
      ? binding.height
      : binding.kind === "dpad" || binding.kind === "left_stick"
        ? width
        : binding.axisY || fallback;
  if (width <= 0) return null;
  return { width, height: height || width };
}

/* -------------------------------- Edit --------------------------------- */

function renderEdit(): void {
  if (!root || !config) return;
  unmountEditor?.();
  unmountEditor = mountEditor({
    container: root,
    config: () => config!,
    commit: async (next, persist = true) => {
      config = next;
      if (info) info.config = { ...info.config, keyMap: next };
      if (!persist) return;
      try {
        await api.saveConfig({ ...info!.config, keyMap: next });
      } catch (error) {
        console.error(errorText(error));
      }
    },
    resolution: () => ({
      width: info?.config.resolution.width ?? 1280,
      height: info?.config.resolution.height ?? 720,
    }),
    exit: () => {
      // The editor's "完成" / Esc: leave edit mode locally first (so the hint
      // layer is shown even if the host call below fails), then tell the host
      // to make the window click-through again and bring the panel back.
      setMode("play", false);
      void setMode("play", true);
      void invoke("show_key_panel").catch(() => undefined);
    },
    onListeningChange: (listening) => {
      // While capturing the next trigger key the native hook must let the key
      // through to this webview instead of swallowing it as a mapped hotkey.
      void invoke("set_key_capture", { active: listening }).catch(() => undefined);
    },
  });
  // The window has just become clickable; make sure the root accepts pointer
  // events so the 完成 button can never hide behind the hint layer.
  if (root) root.style.pointerEvents = "auto";
}

/* -------------------------------- Mode --------------------------------- */

async function setMode(next: Mode, notifyHost: boolean): Promise<void> {
  mode = next;
  document.body.dataset.mode = next === "edit" ? "edit" : "play";

  // `set_overlay_mode` decides the window's click-through flag; the CSS below
  // must agree with it: edit mode takes the mouse, play/hidden must let
  // clicks through to the emulator even before the host answers.
  if (root) root.style.pointerEvents = next === "edit" ? "auto" : "none";
  if (next === "edit") {
    // Keep the low-level hook out of the way while the editor holds focus.
    await invoke("set_key_capture", { active: true }).catch(() => undefined);
    if (!config) await refresh();
    renderEdit();
  } else {
    unmountEditor?.();
    unmountEditor = null;
    await invoke("set_key_capture", { active: false }).catch(() => undefined);
    renderPlay();
  }

  if (notifyHost) {
    await invoke<string>("set_overlay_mode", { mode: next }).catch(() => undefined);
  }
}

async function refresh(): Promise<void> {
  try {
    info = await api.appInfo();
    config = info.config.keyMap;
    if (mode === "edit") renderEdit();
    else renderPlay();
  } catch {
    /* the host may be shutting down */
  }
}

/* --------------------------------- Boot -------------------------------- */

async function boot(): Promise<void> {
  applyTheme();
  await refresh();

  // The host pushes mode changes when the panel is used.
  await listen<{ mode: string; config: KeyMapConfig | null }>(
    "overlay-mode",
    (event) => {
      const payload = event.payload;
      if (payload.config) {
        config = payload.config;
        if (info) info.config = { ...info.config, keyMap: payload.config };
      }
      const next = payload.mode === "edit" ? "edit" : "play";
      if (next !== mode) {
        void setMode(next, false);
      } else if (mode === "play") {
        renderPlay();
      } else {
        // Already editing: rebuild the editor with the new map. renderPlay()
        // here replaced the editor with the hint layer while the window kept
        // capturing the mouse, so the 完成 button vanished and the user was
        // stuck in edit mode.
        renderEdit();
      }
    },
  );

  // Keep the hints in sync with edits made in the panel.
  window.setInterval(() => {
    if (mode === "play") void refresh();
  }, 2000);
}

void boot();

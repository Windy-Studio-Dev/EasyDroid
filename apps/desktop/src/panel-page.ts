// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 EasyDroid contributors

/**
 * The floating key-mapping panel.
 *
 * This is the MuMu-style 浮窗 anchored to the emulator frame. It is the entry
 * point for everything key-mapping related, so the main window's navigation
 * stays free of it:
 *
 * - 键鼠 / 手柄 tabs (MuMu switches palettes this way);
 * - scheme list with new / duplicate / delete;
 * - 显示按键提示 toggle and 按键提示透明度;
 * - 灵敏度;
 * - 键位编辑 button, which switches the overlay into edit mode.
 */

import { api, errorText } from "./api";
import { icon } from "./icons";
import { applyStyle, loadPrefs } from "./prefs";
import { invoke } from "@tauri-apps/api/core";
import type { AppInfo, KeyMapConfig, KeyMapScheme } from "./types";

const root = document.querySelector<HTMLDivElement>("#panel");
if (!root) throw new Error("missing #panel root");

interface State {
  info: AppInfo | null;
  device: "keyboard_mouse" | "gamepad";
  editing: boolean;
  message: string;
}

const state: State = { info: null, device: "keyboard_mouse", editing: false, message: "" };

/* ------------------------------- Helpers ------------------------------- */

function esc(value: unknown): string {
  return String(value ?? "").replace(
    /[&<>"']/g,
    (char) =>
      ({
        "&": "&amp;",
        "<": "&lt;",
        ">": "&gt;",
        '"': "&quot;",
        "'": "&#39;",
      })[char] ?? char,
  );
}

function scheme(): KeyMapScheme | undefined {
  const config = state.info?.config.keyMap;
  if (!config) return undefined;
  return config.schemes.find((entry) => entry.id === config.active) ?? config.schemes[0];
}

function config(): KeyMapConfig | undefined {
  return state.info?.config.keyMap;
}

async function commit(next: KeyMapConfig): Promise<void> {
  if (!state.info) return;
  const updated = { ...state.info.config, keyMap: next };
  state.info.config = updated;
  render();
  try {
    await api.saveConfig(updated);
    // Push the new map to the overlay so hints update without a restart.
    await invoke("notify_overlay", {
      mode: state.editing ? "edit" : "play",
      config: next,
    });
  } catch (error) {
    state.message = errorText(error);
    render();
  }
}

/* ------------------------------- Actions ------------------------------- */

async function refresh(): Promise<void> {
  try {
    state.info = await api.appInfo();
    state.device = state.info.config.keyMap.device;
    render();
  } catch (error) {
    state.message = errorText(error);
    render();
  }
}

async function setEditing(editing: boolean): Promise<void> {
  state.editing = editing;
  try {
    // The emulator window is about to lose the focus to the overlay: make
    // sure the low-level hook does not treat whatever arrives next as a
    // mapping while the user is in the editor.
    await invoke("set_key_capture", { active: editing }).catch(() => undefined);
    await invoke<string>("set_overlay_mode", { mode: editing ? "edit" : "play" });
    if (editing) {
      // The panel gets out of the way while the overlay is being edited.
      await invoke("hide_key_panel").catch(() => undefined);
    }
    // set_overlay_mode only flips the window's click-through flag. The overlay
    // page keeps its own mode ("play" at boot) and renders the editor only
    // after an overlay-mode event, so notify it explicitly.
    await invoke("notify_overlay", {
      mode: editing ? "edit" : "play",
      config: config() ?? null,
    }).catch(() => undefined);
  } catch (error) {
    state.message = errorText(error);
  }
  render();
}

/* -------------------------------- Render ------------------------------- */

function render(): void {
  const current = config();
  const active = scheme();
  if (!root) return;
  if (!state.info || !current) {
    root.innerHTML = `<div class="panel-body"><p class="hint">正在读取配置…</p></div>`;
    return;
  }

  const running = state.info.emulator.running;
  const adbReady = state.info.environment.adb.deviceOnline;

  root.innerHTML = `
  <div class="panel-head">
    <h1>按键方案</h1>
    <span class="badge" title="${running ? (adbReady ? "运行中，按键已生效" : "设备未连接") : "模拟器未运行"}">
      <span class="dot ${running ? (adbReady ? "on" : "warn") : ""}"></span>
    </span>
    <button class="icon" id="close" title="关闭">${icon("x", 16)}</button>
  </div>

  <div class="panel-body">
    <div class="tabs" id="device-tabs">
      <button data-device="keyboard_mouse" data-active="${state.device === "keyboard_mouse"}">键鼠</button>
      <button data-device="gamepad" data-active="${state.device === "gamepad"}">手柄</button>
    </div>

    <div>
      <div class="section-label">方案</div>
      <div class="scheme-row">
        <select id="scheme">
          ${current.schemes
            .map(
              (entry) =>
                `<option value="${esc(entry.id)}" ${entry.id === current.active ? "selected" : ""}>${esc(
                  entry.name || entry.id,
                )}${entry.custom ? "" : "（默认）"}</option>`,
            )
            .join("")}
        </select>
        <button class="btn" id="scheme-new" title="新建方案">＋</button>
        <button class="btn" id="scheme-copy" title="另存为副本">⧉</button>
      </div>
      <div class="scheme-row" style="margin-top:6px">
        <button class="btn" id="scheme-rename" style="flex:1">重命名</button>
        <button class="btn btn-danger" id="scheme-del" ${current.schemes.length <= 1 ? "disabled" : ""}>删除</button>
      </div>
      <p class="hint" style="margin-top:6px">
        当前方案有 ${active?.bindings.length ?? 0} 个按键
      </p>
    </div>

    <div class="divider"></div>

    <div>
      <div class="toggle-row" id="toggle-hints">
        <span>显示按键提示</span>
        <span class="toggle" data-on="${current.showHints}"></span>
      </div>
      <div class="section-label" style="margin-top:8px">按键提示透明度</div>
      <div class="slider-row">
        <input type="range" id="opacity" min="15" max="100" step="1" value="${Math.round(
          current.hintOpacity * 100,
        )}" />
        <span class="value" id="opacity-value">${Math.round(current.hintOpacity * 100)}%</span>
      </div>
    </div>

    <div>
      <div class="section-label">灵敏度</div>
      <div class="slider-row">
        <input type="range" id="sensitivity" min="10" max="300" step="5" value="${Math.round(
          current.sensitivity * 100,
        )}" />
        <span class="value" id="sensitivity-value">${current.sensitivity.toFixed(2)}×</span>
      </div>
    </div>

    <div class="divider"></div>

    <button class="btn btn-primary btn-block" id="edit" ${running ? "" : "disabled"}>
      ${state.editing ? "结束键位编辑" : "键位编辑"}
    </button>
    ${running ? "" : `<p class="hint">启动模拟器后即可编辑键位。</p>`}
    ${
      adbReady || !running
        ? ""
        : `<p class="hint">adb 未连接，按键暂时不会生效。</p>`
    }
    ${state.message ? `<p class="hint" style="color:var(--danger)">${esc(state.message)}</p>` : ""}
  </div>`;

  attach(current);
}

function attach(current: KeyMapConfig): void {
  document.querySelectorAll<HTMLElement>("[data-device]").forEach((element) => {
    element.addEventListener("click", () => {
      state.device = element.dataset.device as State["device"];
      void commit({ ...current, device: state.device });
    });
  });

  document.querySelector<HTMLSelectElement>("#scheme")?.addEventListener("change", (event) => {
    const target = event.target as HTMLSelectElement;
    void commit({ ...current, active: target.value });
  });

  document.querySelector("#scheme-new")?.addEventListener("click", () => {
    const id = `scheme-${Date.now().toString(36)}`;
    const name = `方案 ${current.schemes.length + 1}`;
    const schemeNew: KeyMapScheme = { id, name, bindings: [], custom: true };
    void commit({ ...current, active: id, schemes: [...current.schemes, schemeNew] });
  });

  document.querySelector("#scheme-copy")?.addEventListener("click", () => {
    const source = scheme();
    if (!source) return;
    const id = `scheme-${Date.now().toString(36)}`;
    const copy: KeyMapScheme = {
      id,
      name: `${source.name} 副本`,
      custom: true,
      bindings: source.bindings.map((binding, index) => ({
        ...binding,
        id: `${binding.id}-c${index}`,
      })),
    };
    void commit({ ...current, active: id, schemes: [...current.schemes, copy] });
  });

  document.querySelector("#scheme-rename")?.addEventListener("click", () => {
    const active = scheme();
    if (!active) return;
    const name = window.prompt("方案名称", active.name);
    if (name === null) return;
    const trimmed = name.trim().slice(0, 40);
    if (!trimmed) return;
    void commit({
      ...current,
      schemes: current.schemes.map((entry) =>
        entry.id === active.id ? { ...entry, name: trimmed } : entry,
      ),
    });
  });

  document.querySelector("#scheme-del")?.addEventListener("click", () => {
    if (current.schemes.length <= 1) return;
    const active = scheme();
    if (!active) return;
    if (!window.confirm(`删除方案「${active.name}」？`)) return;
    const remaining = current.schemes.filter((entry) => entry.id !== active.id);
    void commit({ ...current, active: remaining[0].id, schemes: remaining });
  });

  document.querySelector("#toggle-hints")?.addEventListener("click", () => {
    void commit({ ...current, showHints: !current.showHints });
  });

  const opacity = document.querySelector<HTMLInputElement>("#opacity");
  opacity?.addEventListener("input", () => {
    const value = Number(opacity.value) / 100;
    const label = document.querySelector<HTMLElement>("#opacity-value");
    if (label) label.textContent = `${Math.round(value * 100)}%`;
    // Live preview: the overlay follows without persisting on every step.
    void invoke("notify_overlay", {
      mode: state.editing ? "edit" : "play",
      config: { ...current, hintOpacity: value },
    }).catch(() => undefined);
  });
  opacity?.addEventListener("change", () => {
    void commit({ ...current, hintOpacity: Number(opacity.value) / 100 });
  });

  const sensitivity = document.querySelector<HTMLInputElement>("#sensitivity");
  sensitivity?.addEventListener("input", () => {
    const value = Number(sensitivity.value) / 100;
    const label = document.querySelector<HTMLElement>("#sensitivity-value");
    if (label) label.textContent = `${value.toFixed(2)}×`;
  });
  sensitivity?.addEventListener("change", () => {
    void commit({ ...current, sensitivity: Number(sensitivity.value) / 100 });
  });

  document.querySelector("#edit")?.addEventListener("click", () => {
    void setEditing(!state.editing);
  });

  document.querySelector("#close")?.addEventListener("click", () => {
    void invoke("hide_key_panel").catch(() => undefined);
  });
}

/* --------------------------------- Boot -------------------------------- */

async function boot(): Promise<void> {
  // Match the main window's theme so the panel never flashes the wrong colour.
  try {
    const theme = document.documentElement.dataset.theme;
    if (theme !== "light" && theme !== "dark") {
      document.documentElement.dataset.theme = window.matchMedia(
        "(prefers-color-scheme: dark)",
      ).matches
        ? "dark"
        : "light";
    }
  } catch {
    document.documentElement.dataset.theme = "dark";
  }
  try {
    applyStyle(loadPrefs().style);
  } catch {
    /* keep the default style */
  }
  await refresh();
  // The panel stays open while the emulator runs, so keep the status fresh.
  window.setInterval(() => void refresh(), 3000);
}

void boot();

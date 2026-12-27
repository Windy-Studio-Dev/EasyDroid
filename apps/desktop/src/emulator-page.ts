// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 EasyDroid contributors

/**
 * Dedicated emulator window.
 *
 * Opened by the main window right after `start_emulator` succeeds. This page
 * embeds the crosvm display into *this* Tauri window (`embed_emulator_window`
 * reparents the CROSVM window into the HWND this webview lives in), shows a
 * boot progress screen while Android starts, and reveals the guest window only
 * once the guest boot script reports the launcher is ready.
 *
 * The page also hosts MuMu-style in-window panels (key mapping and startup
 * logs). The reparented crosvm pane is a native child window that always
 * paints above the webview, so a panel first hides the pane with
 * `set_emulator_visible(false)` and shows it again when the panel closes.
 */

import { invoke } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { listen } from "@tauri-apps/api/event";
import "./emulator.css";
import "./emulator-panels.css";
import appIconUrl from "../src-tauri/icons/128x128@2x.png";
import { icon } from "./icons";
import { emIcon } from "./emulator-icons";
import { mountKeymapPanel } from "./emulator-keymap";
import { mountLogPanel } from "./emulator-log";
import type { KeymapPanelHandle } from "./emulator-keymap";
import type { LogPanelHandle } from "./emulator-log";
import type { BootProgress, EmbedResult } from "./types";

const root = document.querySelector<HTMLDivElement>("#app")!;

const STAGES: Record<string, string> = {
  vm: "启动虚拟机…",
  adb: "ADB 已连接，系统服务启动中…",
  services: "加载系统服务…",
  launcher: "启动桌面…",
  desktop: "进入桌面…",
  done: "开机完成",
};

const BAR_FALLBACK = 48;

type PanelKind = "keymap" | "log";

let booting = true;
let percent = 5;
let stage = "vm";
let embedded = false;
let resizing = false;
let activePanel: PanelKind | null = null;
let panelHandle: KeymapPanelHandle | LogPanelHandle | null = null;
let panelCapturing = false;
let toastTimer = 0;

/** Panel open/close operations run one at a time (toolbar, Esc, events). */
let panelChain: Promise<void> = Promise.resolve();

function queuePanel(task: () => Promise<void> | void): Promise<void> {
  const run = panelChain.then(task, task).catch((error) => {
    console.error(error);
  });
  panelChain = run;
  return run;
}

function toolbarHeight(): number {
  const bar = document.getElementById("em-bar");
  return Math.round((bar?.getBoundingClientRect().height ?? BAR_FALLBACK) * window.devicePixelRatio);
}

function toast(message: string): void {
  const el = document.getElementById("em-toast");
  if (!el) return;
  el.textContent = message;
  el.classList.add("is-on");
  window.clearTimeout(toastTimer);
  toastTimer = window.setTimeout(() => el.classList.remove("is-on"), 4000);
}

function barHtml(): string {
  const state = booting ? "booting" : "running";
  const stateText = booting ? "启动中" : "运行中";
  return `<header class="em-bar" id="em-bar">
    <div class="em-title">
      <img class="em-title__logo" src="${appIconUrl}" alt="" width="22" height="22" />
      <span class="em-title__name">EasyDroid</span>
      <span class="em-title__sep" aria-hidden="true"></span>
      <span class="em-title__device" id="em-device">Android 12 模拟器</span>
      <span class="em-status" id="em-status" data-state="${state}" title="${booting ? "Android 正在启动" : "模拟器运行中"}"><i class="em-status__dot" aria-hidden="true"></i><span id="em-status-text">${stateText}</span></span>
    </div>
    <div class="em-actions" role="toolbar" aria-label="模拟器控制">
      <div class="em-group" role="group" aria-label="导航">
        <button type="button" class="em-icon-btn" id="em-back" data-tip="返回 · Esc" aria-label="返回">${emIcon("arrow-left", 18)}</button>
        <button type="button" class="em-icon-btn" id="em-home" data-tip="主页 · F1" aria-label="主页">${emIcon("home", 18)}</button>
        <button type="button" class="em-icon-btn" id="em-recents" data-tip="最近任务 · F2" aria-label="最近任务">${emIcon("app-switch", 18)}</button>
      </div>
      <span class="em-rule" aria-hidden="true"></span>
      <div class="em-group" role="group" aria-label="工具">
        <button type="button" class="em-btn" id="em-keymap" data-tip="按键映射" aria-label="按键映射" aria-pressed="false">${icon("keyboard", 16)}<span class="em-btn__label">按键</span></button>
        <button type="button" class="em-btn" id="em-log" data-tip="启动日志" aria-label="启动日志" aria-pressed="false">${icon("terminal", 16)}<span class="em-btn__label">日志</span></button>
      </div>
      <span class="em-rule" aria-hidden="true"></span>
      <div class="em-group" role="group" aria-label="窗口">
        <button type="button" class="em-btn" id="em-fit" data-tip="适配窗口" aria-label="适配窗口">${emIcon("fit", 16)}<span class="em-btn__label">适配窗口</span></button>
        <button type="button" class="em-btn" id="em-detach" data-tip="弹出到桌面" aria-label="弹出到桌面">${icon("external-link", 16)}<span class="em-btn__label">弹出到桌面</span></button>
      </div>
      <div class="em-group em-group--danger" role="group" aria-label="电源">
        <button type="button" class="em-btn em-btn--danger" id="em-stop" data-tip="停止模拟器" aria-label="停止模拟器">${emIcon("power", 16)}<span class="em-btn__label">停止</span></button>
      </div>
    </div>
  </header>`;
}

function bootScreen(): string {
  return `<div class="em-boot">
    <div class="em-boot__inner">
      <div class="em-boot__badge"><img class="em-boot__icon" src="${appIconUrl}" alt="" width="64" height="64" /></div>
      <div class="em-boot__eyebrow">Android 12 · EasyDroid 模拟器</div>
      <h1>正在启动 Android</h1>
      <p class="em-boot__stage" id="em-stage" aria-live="polite">${STAGES[stage] ?? STAGES.vm}</p>
      <div class="em-progress" id="em-progress" role="progressbar" aria-label="启动进度" aria-valuemin="0" aria-valuemax="100" aria-valuenow="${percent}">
        <i id="em-fill" style="width:${percent}%"></i>
      </div>
      <div class="em-boot__meta"><span class="em-boot__pct" id="em-pct">${percent}%</span><span>首次启动可能需要 1–2 分钟</span></div>
      <button type="button" class="em-boot__log" id="em-boot-log">${icon("terminal", 15)}<span>查看启动日志</span></button>
    </div>
    <p class="em-boot__foot">启动完成后会自动显示模拟器画面</p>
  </div>`;
}

function render(): void {
  root.innerHTML = `
  <div class="em-window">
    ${barHtml()}
    <main class="em-surface" id="em-surface">${booting ? bootScreen() : ""}</main>
    <section class="em-panel" id="em-panel" tabindex="-1" aria-label="模拟器面板" hidden></section>
    <div class="em-toast" id="em-toast" role="status" aria-live="polite"></div>
  </div>`;
  bind();
  syncPanelUi();
  paintStatus();
}

function paintStatus(): void {
  const el = document.getElementById("em-status");
  if (!el) return;
  el.dataset.state = booting ? "booting" : "running";
  const text = el.querySelector<HTMLElement>("#em-status-text");
  if (text) text.textContent = booting ? "启动中" : "运行中";
  el.title = booting ? "Android 正在启动" : "模拟器运行中";
}

function paint(): void {
  const fill = document.getElementById("em-fill");
  if (fill) fill.style.width = `${percent}%`;
  const pct = document.getElementById("em-pct");
  if (pct) pct.textContent = `${percent}%`;
  const label = document.getElementById("em-stage");
  if (label) label.textContent = STAGES[stage] ?? STAGES.vm;
  const bar = document.getElementById("em-progress");
  if (bar) bar.setAttribute("aria-valuenow", String(percent));
}

function syncPanelUi(): void {
  const buttons: [PanelKind, string][] = [
    ["keymap", "em-keymap"],
    ["log", "em-log"],
  ];
  for (const [kind, id] of buttons) {
    const button = document.getElementById(id);
    if (!button) continue;
    const on = activePanel === kind;
    button.classList.toggle("is-active", on);
    button.setAttribute("aria-pressed", String(on));
  }
}

function bind(): void {
  const nav = (keycode: string) => {
    void invoke("inject_key", { keycode }).catch((error) => toast(String(error)));
  };
  document.getElementById("em-back")?.addEventListener("click", () => nav("KEYCODE_BACK"));
  document.getElementById("em-home")?.addEventListener("click", () => nav("KEYCODE_HOME"));
  document.getElementById("em-recents")?.addEventListener("click", () => nav("KEYCODE_APP_SWITCH"));
  document.getElementById("em-keymap")?.addEventListener("click", () => void togglePanel("keymap"));
  document.getElementById("em-log")?.addEventListener("click", () => void togglePanel("log"));
  document.getElementById("em-boot-log")?.addEventListener("click", () => void togglePanel("log"));
  document.getElementById("em-fit")?.addEventListener("click", async () => {
    try {
      const result = await invoke<EmbedResult>("resize_emulator_window", {
        top: toolbarHeight(),
      });
      if (result?.attached) {
        embedded = true;
        // resize re-attaches a detached pane; keep it hidden while the boot
        // screen or a webview panel is covering the surface.
        if (booting || activePanel) {
          await invoke("set_emulator_visible", { visible: false }).catch(() => undefined);
        }
      }
      toast("已适配窗口");
    } catch (error) {
      toast(String(error));
    }
  });
  document.getElementById("em-detach")?.addEventListener("click", async () => {
    try {
      await invoke("detach_emulator_window");
      embedded = false;
      toast("画面已弹出到桌面窗口（关闭此窗口不会停止模拟器）");
    } catch (error) {
      toast(String(error));
    }
  });
  document.getElementById("em-stop")?.addEventListener("click", async () => {
    try {
      await queuePanel(() => closePanel({ restore: false }));
      await invoke("detach_emulator_window").catch(() => undefined);
      await invoke("stop_emulator");
    } catch (error) {
      toast(String(error));
    }
    await invoke("close_emulator_window").catch(() => undefined);
  });
  bindKeyboard();
}

/**
 * Host keyboard → guest.
 *
 * The embedded crosvm pane is a native child window. When it owns the keyboard
 * focus (click the picture once), Windows sends keys straight to crosvm's
 * window_keyboard device and nothing here is involved. But the toolbar buttons
 * (返回/主页/多任务/旋转 …) live in the webview: clicking one moves the focus
 * into the webview, and subsequent typing would be swallowed by the page.
 * `guest_keyboard(true)` hands the focus back to the guest pane; while the
 * webview still holds it, keydown is forwarded here as adb `input
 * keyevent/text` (navigation keys Esc→Back, F1→Home, F2→Recents as the
 * default scheme documents; latin text via `input text`). Ctrl/Alt combos are
 * left to the browser.
 *
 * While an in-window panel is open the keyboard belongs to the panel instead
 * (the keymap panel pauses the native hook itself); nothing is forwarded here.
 */
function bindKeyboard(): void {
  const surface = document.getElementById("em-surface");
  let guestFocused = false;
  try {
    guestFocused = localStorage.getItem("easydroid.guestFocus") === "1";
  } catch {
    /* ignore */
  }
  const setGuestFocus = (next: boolean) => {
    if (next === guestFocused) return;
    guestFocused = next;
    try {
      if (next) localStorage.setItem("easydroid.guestFocus", "1");
      else localStorage.removeItem("easydroid.guestFocus");
    } catch {
      /* ignore */
    }
    // Hand the keyboard to the guest pane: the low-level hook may keep its
    // mapped keys (they run before crosvm sees the key and are swallowed
    // there); unbound keys now go straight to crosvm's window_keyboard.
    if (next) void invoke("set_key_capture", { active: false }).catch(() => undefined);
  };
  const takeFocus = () => {
    if (activePanel) return;
    // 0 ms: let the button click finish first (its focus call would win).
    window.setTimeout(() => {
      if (activePanel) return;
      void invoke<boolean>("guest_keyboard", { active: true })
        .then((focused) => {
          if (focused) {
            setGuestFocus(true);
          }
        })
        .catch(() => undefined);
    }, 0);
  };
  surface?.addEventListener("pointerdown", takeFocus);
  // A click on the toolbar (except the buttons that bring their own panel)
  // leaves the focus in the webview; hand it back to the guest pane.
  document.getElementById("em-bar")?.addEventListener("pointerdown", (event) => {
    if (activePanel) return;
    const target = event.target as HTMLElement | null;
    if (target?.closest?.("button")) return;
    takeFocus();
  });
  // Clicking the webview document (not the surface or its children) while it
  // still has focus also returns the keyboard to the guest pane.
  window.addEventListener("pointerdown", (event) => {
    if (activePanel) return;
    const target = event.target as HTMLElement | null;
    if (target?.closest?.("#em-surface, #em-bar button")) return;
    takeFocus();
  });
  for (const id of ["em-back", "em-home", "em-recents"]) {
    document.getElementById(id)?.addEventListener("click", takeFocus);
  }
  let lastKeyAt = 0;
  window.addEventListener(
    "keydown",
    (event) => {
      if (booting || activePanel) return;
      const target = event.target as HTMLElement | null;
      if (target && target.closest?.("input, textarea, select, [contenteditable='true']")) return;
      // Let the browser/OS handle shortcuts that belong to the UI or the host.
      if (event.altKey || event.ctrlKey || event.metaKey) return;
      try {
        if (localStorage.getItem("easydroid.guestFocus") === "1") {
          // The native guest pane (crosvm's window_keyboard) owns the keyboard
          // and has already handled this key. The webview still sees a copy;
          // swallow it so nothing is delivered twice (and stop Space/arrows
          // from scrolling the page).
          event.preventDefault();
          return;
        }
      } catch {
        /* localStorage unavailable: treat as webview focus */
      }
      // The webview holds the focus while processing this key. For a mapped
      // key the native hook already fired (it runs before the window sees the
      // key), so sending it here too would double it: skip keys the active
      // scheme binds. Unbound keys (typing) are what this path is for.
      void invoke<boolean>("is_key_bound", { key: event.key, code: event.code })
        .then((bound) => {
          if (bound) return; // the native hook already delivered / swallowed it
          return deliverKey(event);
        })
        .catch(() => undefined);
    },
    true,
  );

  const deliverKey = (event: KeyboardEvent): void => {
      // For an unbound key the hook did nothing; hold it back for a moment
      // while this path talks to adb. Then give the guest pane its keyboard
      // role back (only when embedded — a popped-out guest is its own window).
      void invoke("set_key_capture", { active: true }).catch(() => undefined);
      window.clearTimeout(captureTimer);
      captureTimer = window.setTimeout(() => {
        void invoke<boolean>("guest_keyboard", { active: true })
          .then((focused) => {
            if (focused) {
              setGuestFocus(true);
            } else {
              void invoke("set_key_capture", { active: false }).catch(() => undefined);
            }
          })
          .catch(() => {
            void invoke("set_key_capture", { active: false }).catch(() => undefined);
          });
      }, 400);
      const key = event.key && event.key.length === 1 ? event.key : event.code;
      const mods: string[] = [];
      if (event.shiftKey) mods.push("shift");
      void invoke<boolean>("guest_key", { key, modifiers: mods })
        .then((handled) => {
          if (!handled) return;
          void 0;
        })
        .catch((error) => {
          const now = Date.now();
          if (now - lastKeyAt > 1500) {
            lastKeyAt = now;
            toast(String(error));
          }
        });
  };
}

let captureTimer = 0;

/* ------------------------------- Panels -------------------------------- */

async function openPanel(kind: PanelKind): Promise<void> {
  const host = document.getElementById("em-panel");
  if (!host) return;
  activePanel = kind;
  panelCapturing = false;
  host.hidden = false;
  host.dataset.panel = kind;
  host.innerHTML = "";
  syncPanelUi();
  // crosvm always paints above the webview: hide it before drawing the panel.
  try {
    await invoke("set_emulator_visible", { visible: false });
  } catch {
    /* no embedded pane yet (still booting / detached) */
  }
  void invoke("guest_keyboard", { active: false }).catch(() => undefined);
  if (kind === "keymap") {
    panelHandle = mountKeymapPanel(host, {
      onClose: () => void queuePanel(() => closePanel()),
      onCaptureChange: (capturing) => {
        panelCapturing = capturing;
      },
    });
  } else {
    panelHandle = mountLogPanel(host, {
      onClose: () => void queuePanel(() => closePanel()),
    });
  }
  host.focus({ preventScroll: true });
}

async function closePanel(options: { restore?: boolean } = {}): Promise<void> {
  if (!activePanel) return;
  const wasCapturing = panelCapturing;
  panelCapturing = false;
  const handle = panelHandle;
  panelHandle = null;
  try {
    handle?.destroy();
  } catch {
    /* ignore */
  }
  activePanel = null;
  const host = document.getElementById("em-panel");
  if (host) {
    host.hidden = true;
    host.innerHTML = "";
    delete host.dataset.panel;
  }
  syncPanelUi();
  if (wasCapturing) await invoke("set_key_capture", { active: false }).catch(() => undefined);
  if (options.restore !== false && !booting) {
    try {
      await invoke("set_emulator_visible", { visible: true });
    } catch {
      /* ignore */
    }
    if (embedded) void invoke("guest_keyboard", { active: true }).catch(() => undefined);
  }
}

function togglePanel(kind: PanelKind): Promise<void> {
  return queuePanel(async () => {
    if (activePanel === kind) {
      await closePanel();
      return;
    }
    if (activePanel) await closePanel({ restore: false });
    await openPanel(kind);
  });
}

/* ------------------------------- Booting ------------------------------- */

async function finishBoot(): Promise<void> {
  if (!booting) return;
  booting = false;
  paintStatus();
  if (!activePanel) {
    try {
      await invoke("set_emulator_visible", { visible: true });
    } catch {
      /* older backends always show the pane */
    }
  }
  window.setInterval(() => void invoke("adb_connect").catch(() => undefined), 10_000);
  const surface = document.getElementById("em-surface");
  if (surface) surface.innerHTML = "";
}

async function pollBoot(): Promise<void> {
  const startedAt = Date.now();
  while (booting) {
    try {
      // adb only sees the guest after `adb connect` on the slirp-forwarded port.
      await invoke("adb_connect").catch(() => undefined);
      const progress = await invoke<BootProgress>("boot_progress");
      if (progress.percent > percent) percent = progress.percent;
      if (progress.stage) stage = progress.stage;
      paint();
      // The first embed runs at page load (app start) and can miss the crosvm
      // window; attach as soon as boot progress says the VM is running.
      if (progress.running && !embedded) {
        await embedEmulator();
      }
      if (progress.done) break;
    } catch {
      /* boot_progress is missing on older backends; timeout reveals anyway */
    }
    if (Date.now() - startedAt > 240_000) break;
    await new Promise<void>((resolve) => window.setTimeout(resolve, 800));
  }
  await finishBoot();
}

async function embedEmulator(): Promise<void> {
  try {
    await invoke("embed_emulator_window", { top: toolbarHeight(), hidden: true });
    embedded = true;
  } catch (error) {
    toast(`无法嵌入 crosvm 窗口：${String(error)}`);
  }
}

async function start(): Promise<void> {
  render();
  await new Promise<void>((resolve) =>
    requestAnimationFrame(() => requestAnimationFrame(() => resolve())),
  );

  // Do NOT pass the crosvm main pid: the visible CROSVM window belongs to
  // crosvm's GPU child process, so a pid filter would never match it (that is
  // why the guest window stayed a separate top-level window before).
  await embedEmulator();

  window.addEventListener("resize", () => {
    if (!embedded || resizing) return;
    resizing = true;
    void invoke("resize_emulator_window", { top: toolbarHeight() })
      .catch(() => undefined)
      .finally(() => {
        resizing = false;
      });
  });

  // Closing this window should give the guest its own window back rather than
  // destroying the child pane along with the parent.
  void getCurrentWindow()
    .onCloseRequested(async () => {
      await queuePanel(() => closePanel({ restore: false }));
      if (embedded) await invoke("detach_emulator_window").catch(() => undefined);
    })
    .catch(() => undefined);

  // Esc closes an open panel (the keymap panel ignores this while it is
  // listening for a new key, because Esc is a valid binding).
  window.addEventListener(
    "keydown",
    (event) => {
      if (event.key !== "Escape" || !activePanel || panelCapturing) return;
      event.preventDefault();
      event.stopPropagation();
      void queuePanel(() => closePanel());
    },
    true,
  );

  // The window is created hidden in lib.rs setup, so this page loads at app
  // startup (and its first boot loop may have timed out while nothing ran).
  // open_emulator_window emits `emulator-show` every time it is asked to show
  // the window: re-arm the progress screen and the boot polling then.
  void listen("emulator-show", () => {
    void (async () => {
      await queuePanel(async () => {
        await closePanel({ restore: false });
        booting = true;
        percent = 5;
        stage = "vm";
        render();
      });
      await embedEmulator();
      void pollBoot();
    })();
  }).catch(() => undefined);

  void pollBoot();
}

void start();

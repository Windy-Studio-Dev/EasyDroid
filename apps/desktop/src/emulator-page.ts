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
 */

import { invoke } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import "./emulator.css";
import appIconUrl from "../src-tauri/icons/128x128@2x.png";

const root = document.querySelector<HTMLDivElement>("#app")!;

interface BootProgress {
  running: boolean;
  done: boolean;
  percent: number;
  stage: string;
}

const STAGES: Record<string, string> = {
  vm: "启动虚拟机…",
  adb: "ADB 已连接，系统服务启动中…",
  services: "加载系统服务…",
  launcher: "启动桌面…",
  desktop: "进入桌面…",
  done: "开机完成",
};

let booting = true;
let percent = 5;
let stage = "vm";
let embedded = false;
let resizing = false;

function toolbarHeight(): number {
  const bar = document.getElementById("em-bar");
  return Math.round((bar?.getBoundingClientRect().height ?? 52) * window.devicePixelRatio);
}

function toast(message: string): void {
  const el = document.getElementById("em-toast");
  if (!el) return;
  el.textContent = message;
  el.classList.add("is-on");
  window.setTimeout(() => el.classList.remove("is-on"), 4000);
}

function bootScreen(): string {
  return `<div class="em-boot">
    <div class="em-boot__inner">
      <img class="em-boot__icon" src="${appIconUrl}" alt="" width="72" height="72" />
      <h1>正在启动 Android</h1>
      <p class="em-boot__stage" id="em-stage">${STAGES[stage] ?? STAGES.vm}</p>
      <div class="em-progress" id="em-progress" role="progressbar" aria-valuemin="0" aria-valuemax="100" aria-valuenow="${percent}">
        <i id="em-fill" style="width:${percent}%"></i>
      </div>
      <div class="em-boot__meta"><span id="em-pct">${percent}%</span><span>开机完成后会自动显示画面</span></div>
    </div>
  </div>`;
}

function render(): void {
  root.innerHTML = `
  <div class="em-window">
    <header class="em-bar" id="em-bar">
      <div class="em-title">
        <img src="${appIconUrl}" alt="" width="26" height="26" />
        <strong>EasyDroid</strong>
        <span>Android 12 · 模拟器</span>
      </div>
      <div class="em-actions">
        <button type="button" class="em-btn" id="em-back" title="返回 (Esc)">返回</button>
        <button type="button" class="em-btn" id="em-home" title="主页 (F1)">主页</button>
        <button type="button" class="em-btn" id="em-recents" title="最近任务 (F2)">多任务</button>
        <button type="button" class="em-btn" id="em-keymap">按键映射</button>
        <button type="button" class="em-btn" id="em-fit">适配窗口</button>
        <button type="button" class="em-btn" id="em-detach">弹出到桌面</button>
        <button type="button" class="em-btn em-btn--stop" id="em-stop">停止</button>
      </div>
    </header>
    <main class="em-surface" id="em-surface">
      ${booting ? bootScreen() : ""}
    </main>
    <div class="em-toast" id="em-toast" role="status"></div>
  </div>`;
  bind();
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

function bind(): void {
  const nav = (keycode: string) => {
    void invoke("inject_key", { keycode }).catch((error) => toast(String(error)));
  };
  document.getElementById("em-back")?.addEventListener("click", () => nav("KEYCODE_BACK"));
  document.getElementById("em-home")?.addEventListener("click", () => nav("KEYCODE_HOME"));
  document.getElementById("em-recents")?.addEventListener("click", () => nav("KEYCODE_APP_SWITCH"));
  document.getElementById("em-keymap")?.addEventListener("click", () => {
    void invoke("show_key_panel").catch((error) => toast(String(error)));
  });
  document.getElementById("em-fit")?.addEventListener("click", async () => {
    try {
      await invoke("resize_emulator_window", { top: toolbarHeight() });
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
      await invoke("detach_emulator_window").catch(() => undefined);
      await invoke("stop_emulator");
    } catch (error) {
      toast(String(error));
    }
    await invoke("close_emulator_window").catch(() => undefined);
  });
}

async function finishBoot(): Promise<void> {
  if (!booting) return;
  booting = false;
  try {
    await invoke("set_emulator_visible", { visible: true });
  } catch {
    /* older backends always show the pane */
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
      if (progress.done) break;
    } catch {
      /* boot_progress is missing on older backends; timeout reveals anyway */
    }
    if (Date.now() - startedAt > 240_000) break;
    await new Promise<void>((resolve) => window.setTimeout(resolve, 800));
  }
  await finishBoot();
}

async function start(): Promise<void> {
  render();
  await new Promise<void>((resolve) =>
    requestAnimationFrame(() => requestAnimationFrame(() => resolve())),
  );

  // Do NOT pass the crosvm main pid: the visible CROSVM window belongs to
  // crosvm's GPU child process, so a pid filter would never match it (that is
  // why the guest window stayed a separate top-level window before).
  try {
    await invoke("embed_emulator_window", { top: toolbarHeight(), hidden: true });
    embedded = true;
  } catch (error) {
    toast(`无法嵌入 crosvm 窗口：${String(error)}`);
  }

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
      if (embedded) await invoke("detach_emulator_window").catch(() => undefined);
    })
    .catch(() => undefined);

  void pollBoot();
}

void start();

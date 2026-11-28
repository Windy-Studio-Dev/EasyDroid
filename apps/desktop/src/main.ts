// SPDX-License-Identifier: MIT
// Copyright (c) 2026 EasyDroid contributors

import "./styles.css";
import { confirm, open } from "@tauri-apps/plugin-dialog";
import { listen } from "@tauri-apps/api/event";
import { api, errorText, isTauri } from "./api";
import { icon, type IconName } from "./icons";
import { attachKeyOverlay, renderKeyOverlay } from "./key-overlay";
import type { PluginHandle } from "./plugin-host";
import { applyTheme, loadPrefs, savePrefs, type Locale, type Theme } from "./prefs";
import { escapeHtml as esc, toast } from "./toast";
import type { AppConfig, AppInfo } from "./types";

type Tab = "devices" | "plugins" | "settings" | "about";
type InstallKind = "system" | "houdini" | "libndk";


const app = document.querySelector<HTMLDivElement>("#app");
if (!app) throw new Error("missing #app root element");
const root = app;

const prefs = loadPrefs();
applyTheme(prefs.theme);
window
  .matchMedia("(prefers-color-scheme: light)")
  .addEventListener("change", () => prefs.theme === "system" && applyTheme("system"));

const state = {
  tab: "devices" as Tab,
  info: null as AppInfo | null,
  bootError: "",
  busy: false,
  startedAt: null as number | null,
  configOpen: false,
  recording: null as string | null,
  install: {} as Partial<Record<InstallKind, number>>,
  pluginConsole: [] as string[],
  activePlugins: new Map<string, PluginHandle>(),
  polling: 0,
  crashSeen: false,
};

/* ------------------------------- Helpers ------------------------------- */

function byId<T extends HTMLElement>(id: string): T | null {
  return root.querySelector<T>(`#${id}`);
}

function on(id: string, type: string, handler: (event: Event) => void): void {
  byId(id)?.addEventListener(type, handler);
}

function navButton(id: Tab, name: IconName, label: string): string {
  const active = state.tab === id;
  return `<button data-tab="${id}" title="${esc(label)}"
    class="group relative flex items-center justify-center w-11 h-11 rounded-xl transition-all duration-200
      ${active ? "bg-accent-soft text-accent" : "text-zinc-500 hover:text-zinc-200 hover:bg-surface-hover/60 active:scale-95"}">
    ${active ? '<span class="absolute -left-2 top-1/2 -translate-y-1/2 w-[3px] h-5 rounded-full bg-accent"></span>' : ""}
    ${icon(name, 20)}
  </button>`;
}

function shell(page: string): string {
  const running = state.info?.emulator.running ?? false;
  return `
  <div class="flex h-full">
    <aside class="w-[76px] shrink-0 flex flex-col items-center py-4 gap-1">
      <nav class="flex flex-col items-center gap-1">
        ${navButton("devices", "devices", "设备")}
        ${navButton("plugins", "plugins", "插件商店")}
      </nav>
      <div class="mt-auto flex flex-col items-center gap-1">
        ${navButton("settings", "settings", "设置")}
        ${navButton("about", "about", "关于")}
      </div>
      <span class="mt-2 w-1.5 h-1.5 rounded-full ${running ? "bg-emerald-500" : "bg-zinc-700"}"></span>
    </aside>
    <main class="flex-1 min-w-0 overflow-y-auto px-7 py-6">
      ${state.bootError ? `<div class="mb-4 card border-amber-500/30 px-4 py-3 text-[13px] text-amber-400">${esc(state.bootError)}</div>` : ""}
      ${page}
    </main>
  </div>`;
}

/* ------------------------------- Devices ------------------------------- */

function uptime(): string {
  if (!state.startedAt) return "";
  const seconds = Math.floor((Date.now() - state.startedAt) / 1000);
  const h = Math.floor(seconds / 3600);
  const m = Math.floor((seconds % 3600) / 60);
  const s = seconds % 60;
  return h > 0 ? `${h}:${String(m).padStart(2, "0")}:${String(s).padStart(2, "0")}` : `${m}:${String(s).padStart(2, "0")}`;
}

function deviceStatus(): { dot: string; label: string } {
  if (state.busy) return { dot: "dot-starting", label: "启动中" };
  if (state.info?.emulator.running) return { dot: "dot-running", label: "运行中" };
  return { dot: "dot-stopped", label: "已停止" };
}

function rendererLabel(value: AppConfig["renderer"]): string {
  switch (value) {
    case "angle":
      return "DirectX（较高性能）";
    case "vulkan":
      return "Vulkan（极致性能）";
    default:
      return "软件渲染（兼容）";
  }
}

function deviceCard(): string {
  const info = state.info!;
  const cfg = info.config;
  const env = info.environment;
  const running = info.emulator.running;
  const ready = env.qemuPresent && env.systemImagePresent;
  const status = deviceStatus();

  return `
  <article class="card p-5 transition-all duration-200 hover:border-zinc-700 hover:shadow-lift">
    <div class="flex items-start gap-4">
      <div class="device-badge ${running ? "device-badge-on" : ""}">
        ${icon("smartphone", 22)}
      </div>
      <div class="flex-1 min-w-0">
        <div class="flex items-center gap-2">
          <h3 class="text-[15px] font-semibold text-zinc-100 truncate">EasyDroid x86_64</h3>
          <span class="badge"><span class="dot ${status.dot}"></span>${status.label}</span>
          ${running && state.startedAt ? `<span class="chip font-mono">${uptime()}</span>` : ""}
        </div>
        <p class="text-[12px] text-zinc-500 mt-0.5">LineageOS · x86_64</p>
        <div class="flex flex-wrap gap-1.5 mt-3">
          <span class="chip">${cfg.ramMb / 1024} GB 内存</span>
          <span class="chip">${cfg.cpuCores} 核</span>
          <span class="chip">${cfg.resolution.width}×${cfg.resolution.height}</span>
          <span class="chip">${esc(rendererLabel(cfg.renderer))}</span>
        </div>
      </div>
    </div>
    ${
      running
        ? `<div class="emulator-surface mt-4" id="emulator-surface">
             <div class="emulator-placeholder">
               <span class="text-[12px] text-zinc-500">模拟器画面</span>
             </div>
             ${renderKeyOverlay({
               config: () => state.info!.config,
               update: (keyMap, persist = true) => updateKeyMap(keyMap, persist),
               port: () => state.info!.config.adbPort,
             })}
           </div>`
        : ""
    }
    <div class="flex items-center gap-1.5 mt-4">
      <button class="btn-primary flex-1" id="btn-start" ${running || state.busy || !ready ? "disabled" : ""}>
        ${icon("play", 14)}${state.busy ? "启动中…" : "启动"}
      </button>
      <button class="btn-ghost" id="btn-stop" ${!running || state.busy ? "disabled" : ""}>${icon("stop", 14)}停止</button>
      <button class="btn-ghost" id="btn-configure">${icon("sliders", 14)}配置</button>
    </div>
  </article>`;
}

function devicesPage(): string {
  const env = state.info!.environment;
  const envOk = env.qemuPresent && env.systemImagePresent;

  return `
  <header class="flex items-start justify-between gap-4 mb-6">
    <div>
      <h1 class="text-[22px] font-semibold tracking-tight bg-gradient-to-r from-zinc-100 to-zinc-400 bg-clip-text text-transparent">设备</h1>
      <p class="text-[13px] text-zinc-500 mt-1">
        ${envOk ? "环境就绪" : "尚未安装系统镜像"} · QEMU ${env.qemuPresent ? "✓" : "✕"} · WHPX ${env.whpxLibraryPresent ? "✓" : "✕"}
      </p>
    </div>
    <div class="flex items-center gap-1">
      <button class="btn-ghost btn-sm" id="btn-import">${icon("import", 14)}导入</button>
      <button class="btn-primary btn-sm" id="btn-add">${icon("plus", 14)}添加设备</button>
    </div>
  </header>
  <div class="grid grid-cols-1 xl:grid-cols-2 gap-4">
    ${deviceCard()}
  </div>`;
}

/* ------------------------------ Configure ------------------------------ */

function configModal(): string {
  const cfg = state.info!.config;
  const ramGb = cfg.ramMb / 1024;

  return `
  <div class="modal-backdrop" id="modal-backdrop">
    <div class="modal">
      <div class="flex items-center justify-between">
        <h2 class="text-[16px] font-semibold">配置设备</h2>
        <button class="icon-btn" id="cfg-cancel">${icon("close", 16)}</button>
      </div>

      <section>
        <h3 class="section-title"><span class="section-dot bg-accent"></span>性能</h3>
        <div class="space-y-4 mt-3">
          <div>
            <div class="flex items-baseline justify-between mb-2">
              <label class="field-label mb-0">内存</label>
              <span class="text-[13px] font-medium text-zinc-200" id="cfg-ram-value">${ramGb} GB${ramGb === 4 ? "（推荐）" : ""}</span>
            </div>
            <input class="range" id="cfg-ram" type="range" min="1" max="16" step="1" value="${ramGb}" />
          </div>
          <div>
            <div class="flex items-baseline justify-between mb-2">
              <label class="field-label mb-0">CPU 核心</label>
              <span class="text-[13px] font-medium text-zinc-200" id="cfg-cores-value">${cfg.cpuCores} 核${cfg.cpuCores === 4 ? "（推荐）" : ""}</span>
            </div>
            <input class="range" id="cfg-cores" type="range" min="1" max="16" step="1" value="${cfg.cpuCores}" />
          </div>
          <div>
            <label class="field-label">加速方式</label>
            <select class="input" id="cfg-accel">
              <option value="whpx" ${cfg.accel === "whpx" ? "selected" : ""}>WHPX — 硬件加速（推荐）</option>
              <option value="tcg" ${cfg.accel === "tcg" ? "selected" : ""}>TCG — 纯软件，性能最低</option>
            </select>
          </div>
        </div>
      </section>

      <section>
        <h3 class="section-title"><span class="section-dot bg-info"></span>图形</h3>
        <div class="mt-3">
          <label class="field-label">图形后端</label>
          <select class="input" id="cfg-renderer">
            <option value="angle" ${cfg.renderer === "angle" ? "selected" : ""}>DirectX — 兼容性最好，性能较高</option>
            <option value="vulkan" ${cfg.renderer === "vulkan" ? "selected" : ""}>Vulkan — 极致性能，需较新显卡</option>
            <option value="software" ${cfg.renderer === "software" ? "selected" : ""}>软件渲染 — 兼容性优先，性能最低</option>
          </select>
        </div>
        <div class="grid grid-cols-3 gap-3 mt-3">
          <div><label class="field-label">宽度</label><input class="input" id="cfg-width" type="number" value="${cfg.resolution.width}" /></div>
          <div><label class="field-label">高度</label><input class="input" id="cfg-height" type="number" value="${cfg.resolution.height}" /></div>
          <div><label class="field-label">DPI</label><input class="input" id="cfg-dpi" type="number" value="${cfg.resolution.dpi}" /></div>
        </div>
      </section>

      <section>
        <h3 class="section-title"><span class="section-dot bg-warn"></span>系统</h3>
        <div class="mt-3">
          <label class="field-label">ARM 兼容层</label>
          <select class="input" id="cfg-translation">
            <option value="none" ${cfg.translationLayer === "none" ? "selected" : ""}>不启用</option>
            <option value="houdini" ${cfg.translationLayer === "houdini" ? "selected" : ""}>Libhoudini — Intel 方案</option>
            <option value="libndk" ${cfg.translationLayer === "libndk" ? "selected" : ""}>libndk — Google 方案</option>
          </select>
        </div>
        <div class="mt-3">
          <label class="field-label">ADB 端口</label>
          <input class="input" id="cfg-adb" type="number" value="${cfg.adbPort}" />
        </div>
      </section>

      <div class="flex justify-end gap-2 pt-1">
        <button class="btn-ghost" id="cfg-close">取消</button>
        <button class="btn-primary" id="cfg-save">保存</button>
      </div>
    </div>
  </div>`;
}

/* ------------------------------- Plugins ------------------------------- */

function pluginsPage(): string {
  const catalog = state.info!.plugins;

  const installed = catalog.plugins
    .map(
      (plugin) => `
      <div class="card p-4 flex items-start gap-3">
        <div class="w-9 h-9 shrink-0 grid place-items-center rounded-lg bg-accent-soft text-accent">
          ${icon("plugins", 18)}
        </div>
        <div class="min-w-0 flex-1">
          <div class="flex items-center gap-2">
            <h3 class="text-[14px] font-semibold truncate">${esc(plugin.manifest.name)}</h3>
            <span class="chip">v${esc(plugin.manifest.version)}</span>
            <span class="chip !bg-success-soft !text-success">已安装</span>
          </div>
          <p class="text-[12px] text-zinc-500 mt-1">${esc(plugin.manifest.description ?? plugin.manifest.id)}</p>
          <div class="flex flex-wrap gap-1 mt-2">
            ${plugin.manifest.permissions.map((p) => `<span class="chip">${esc(p.replace(/_/g, " "))}</span>`).join("")}
          </div>
        </div>
        <div class="flex flex-col gap-1">
          <button class="btn-ghost btn-sm" data-plugin-toggle="${esc(plugin.manifest.id)}">${plugin.enabled ? "禁用" : "启用"}</button>
          <button class="btn-danger btn-sm" data-plugin-remove="${esc(plugin.manifest.id)}">卸载</button>
        </div>
      </div>`,
    )
    .join("");

  const broken = catalog.broken
    .map(
      (entry) => `
      <div class="card p-4 border-danger/30">
        <p class="text-[13px] text-danger">${esc(entry.dir)}</p>
        <p class="text-[12px] text-zinc-500 mt-1">${esc(entry.error)}</p>
      </div>`,
    )
    .join("");

  const empty = !installed && !broken;

  return `
  <header class="flex items-start justify-between gap-4 mb-6">
    <div>
      <h1 class="text-[22px] font-semibold tracking-tight">插件</h1>
      <p class="text-[13px] text-zinc-500 mt-1">把插件文件夹放到项目的 <code class="text-zinc-400">Plugins/</code> 目录即可被识别。</p>
    </div>
    <button class="btn-ghost btn-sm" id="btn-install-local">${icon("import", 14)}从文件夹安装</button>
  </header>

  ${
    empty
      ? `<div class="card p-10 flex flex-col items-center justify-center text-center gap-3">
           <div class="w-12 h-12 grid place-items-center rounded-xl bg-surface-hover text-zinc-600">
             ${icon("plugins", 24)}
           </div>
           <div>
             <p class="text-[14px] font-medium text-zinc-300">还没有安装任何插件</p>
             <p class="text-[12.5px] text-zinc-500 mt-1">插件可以提供额外的设备控制、截图或调试能力。</p>
           </div>
         </div>`
      : `<div class="grid grid-cols-1 lg:grid-cols-2 gap-3">${installed}${broken}</div>`
  }`;
}

/* ------------------------------- Settings ------------------------------ */

function installCard(kind: InstallKind, title: string, done: boolean, desc: string): string {
  const progress = state.install[kind];
  const busy = progress !== undefined && progress < 100;
  const statusText = done ? "已安装" : busy ? "正在安装…" : "未安装";
  const dot = done ? "dot-running" : busy ? "dot-starting" : "dot-stopped";

  const tone = kind === "system" ? "border-l-info" : kind === "houdini" ? "border-l-accent" : "border-l-warn";

  return `
  <div class="card p-4 border-l-2 ${tone}">
    <div class="flex items-start justify-between gap-3">
      <div>
        <h3 class="text-[14px] font-semibold">${esc(title)}</h3>
        <p class="text-[12px] text-zinc-500 mt-0.5">${esc(desc)}</p>
      </div>
      <span class="badge"><span class="dot ${dot}"></span>${statusText}</span>
    </div>
    ${
      busy
        ? `<div class="mt-3 h-1 rounded-full bg-surface-base overflow-hidden">
             <div class="h-full bg-accent rounded-full transition-all duration-300" style="width:${progress}%"></div>
           </div>`
        : ""
    }
    <div class="mt-3">
      <button class="btn-primary btn-sm" data-install="${kind}" ${busy ? "disabled" : ""}>
        ${busy ? "安装中…" : done ? "重新安装" : "一键安装"}
      </button>
    </div>
  </div>`;
}

function settingsPage(): string {
  const info = state.info!;
  const env = info.environment;

  return `
  <header class="mb-6">
    <h1 class="text-[22px] font-semibold tracking-tight">设置</h1>
  </header>

  <section class="card p-5 mb-4">
    <h2 class="text-[14px] font-semibold mb-4">外观</h2>
    <div class="grid grid-cols-2 gap-4">
      <div>
        <label class="field-label">语言</label>
        <select class="input" id="pref-locale">
          <option value="zh" ${prefs.locale === "zh" ? "selected" : ""}>简体中文</option>
          <option value="en" ${prefs.locale === "en" ? "selected" : ""}>English</option>
        </select>
      </div>
      <div>
        <label class="field-label">主题</label>
        <select class="input" id="pref-theme">
          <option value="system" ${prefs.theme === "system" ? "selected" : ""}>跟随系统</option>
          <option value="dark" ${prefs.theme === "dark" ? "selected" : ""}>深色</option>
          <option value="light" ${prefs.theme === "light" ? "selected" : ""}>浅色</option>
        </select>
      </div>
    </div>
  </section>

  <h2 class="text-[14px] font-semibold mb-3 flex items-center gap-2">
    <span class="section-dot bg-info"></span>系统组件
  </h2>
  <div class="grid grid-cols-1 md:grid-cols-3 gap-4 mb-4">
    ${installCard("system", "系统镜像", env.systemImagePresent, "LineageOS x86_64")}
    ${installCard("houdini", "Libhoudini", env.translationLayerFiles > 0, "ARM 应用兼容层")}
    ${installCard("libndk", "libndk", false, "ARM 应用兼容层")}
  </div>

  <section class="card p-5">
    <h2 class="text-[14px] font-semibold mb-3">存储位置</h2>
    <div class="space-y-2 text-[12.5px]">
      <div class="flex justify-between gap-4"><span class="text-zinc-500">数据目录</span><span class="font-mono text-zinc-400 truncate">${esc(info.dirs.root)}</span></div>
      <div class="flex justify-between gap-4"><span class="text-zinc-500">镜像目录</span><span class="font-mono text-zinc-400 truncate">${esc(info.dirs.images)}</span></div>
    </div>
    <button class="btn-ghost btn-sm mt-4" id="btn-open-data">${icon("folder", 14)}打开目录</button>
  </section>`;
}

/* -------------------------------- About -------------------------------- */

function aboutPage(): string {
  const info = state.info!;
  return `
  <header class="mb-6">
    <h1 class="text-[22px] font-semibold tracking-tight">关于</h1>
  </header>

  <section class="card p-6 mb-4 about-hero">
    <div class="flex items-center gap-4">
      <div class="text-[20px] font-semibold tracking-tight leading-none">
        <span class="text-zinc-100">Easy</span><span class="bg-gradient-to-r from-accent to-info bg-clip-text text-transparent">Droid</span>
      </div>
      <span class="chip">v${esc(info.appVersion)}</span>
    </div>
    <p class="text-[13px] text-zinc-400 mt-3 leading-relaxed">
      开源 Android 模拟器前端，让 LineageOS 在 Windows 上开箱即用。
    </p>
    <div class="flex flex-wrap gap-2 mt-4">
      <a class="btn-ghost btn-sm" href="https://github.com/Windy-Xiaofei/easydroid" target="_blank" rel="noreferrer">GitHub 仓库</a>
      <a class="btn-ghost btn-sm" href="https://github.com/Windy-Xiaofei/easydroid/issues/new" target="_blank" rel="noreferrer">反馈问题</a>
    </div>
  </section>

  <div class="grid grid-cols-1 md:grid-cols-2 gap-4">
    <section class="card p-5">
      <h2 class="text-[14px] font-semibold mb-3">技术栈</h2>
      <ul class="space-y-1.5 text-[12.5px] text-zinc-400">
        <li>QEMU — 虚拟机（GPL-2.0-or-later）</li>
        <li>ANGLE — OpenGL ES → DirectX/Vulkan（BSD 类）</li>
        <li>LineageOS — 客户机系统（Apache-2.0 为主）</li>
        <li>Tauri 2 + Rust — 桌面外壳</li>
        <li>Tailwind CSS — 界面样式</li>
        <li>Lucide — 图标（ISC）</li>
      </ul>
    </section>

    <section class="card p-5">
      <h2 class="text-[14px] font-semibold mb-3">许可证</h2>
      <p class="text-[12.5px] text-zinc-400 leading-relaxed">
        EasyDroid 代码以 <strong class="text-zinc-200">MIT</strong> 许可发布；
        “EasyDroid” 名称与图标保留商标权。第三方项目保留各自许可证，
        本项目不附带任何专有二进制。
      </p>
      <p class="text-[12.5px] text-zinc-500 mt-3">
        开发者：<span class="text-zinc-300">Windy-Xiaofei</span> 与 EasyDroid 贡献者
      </p>
    </section>
  </div>`;
}

/* ------------------------------- Handlers ------------------------------ */

function attachDevices(): void {
  on("btn-start", "click", async () => {
    if (state.busy) return;
    state.busy = true;
    render();
    try {
      // One-click first run: if anything is missing, fetch it before booting.
      const env = state.info!.environment;
      if (!env.systemImagePresent || env.translationLayerFiles === 0) {
        toast("正在自动下载系统组件，请稍候…");
        await api.bootstrap();
        await loadInfo();
      }
      await api.startEmulator();
      state.startedAt = Date.now();
      state.crashSeen = false;
      await loadInfo();
      void embedEmulator();
      toast("模拟器已启动", "success");
    } catch (error) {
      toast(errorText(error), "error");
    } finally {
      state.busy = false;
      render();
    }
  });

  on("btn-stop", "click", async () => {
    if (state.busy) return;
    state.busy = true;
    render();
    try {
      await api.stopEmulator();
      await api.releaseEmbed().catch(() => undefined);
      state.startedAt = null;
      await loadInfo();
      toast("模拟器已停止");
    } catch (error) {
      toast(errorText(error), "error");
    } finally {
      state.busy = false;
      render();
    }
  });

  on("btn-configure", "click", () => {
    state.configOpen = true;
    render();
  });

  on("btn-add", "click", () => {
    state.configOpen = true;
    render();
  });

  on("btn-import", "click", async () => {
    const selected = await open({
      multiple: false,
      title: "导入设备配置",
      filters: [{ name: "配置", extensions: ["json", "ini", "cfg"] }],
    });
    if (typeof selected === "string") toast("导入功能即将上线", "warn");
  });

  if (state.info?.emulator.running) {
    attachKeyOverlay({
      config: () => state.info!.config,
      update: (keyMap, persist = true) => updateKeyMap(keyMap, persist),
      port: () => state.info!.config.adbPort,
    });
  }

  attachModal();
}

function attachModal(): void {
  const backdrop = byId<HTMLDivElement>("modal-backdrop");
  if (!backdrop) return;

  backdrop.addEventListener("click", (event) => {
    if (event.target === backdrop) {
      state.configOpen = false;
      state.recording = null;
      render();
    }
  });

  const close = () => {
    state.configOpen = false;
    state.recording = null;
    render();
  };
  on("cfg-cancel", "click", close);
  on("cfg-close", "click", close);

  const ram = byId<HTMLInputElement>("cfg-ram");
  ram?.addEventListener("input", () => {
    const label = byId<HTMLElement>("cfg-ram-value");
    const gb = Number(ram.value);
    if (label) label.textContent = `${gb} GB${gb === 4 ? "（推荐）" : ""}`;
  });

  const cores = byId<HTMLInputElement>("cfg-cores");
  cores?.addEventListener("input", () => {
    const label = byId<HTMLElement>("cfg-cores-value");
    const value = Number(cores.value);
    if (label) label.textContent = `${value} 核${value === 4 ? "（推荐）" : ""}`;
  });

  on("cfg-save", "click", async () => {
    const cfg = state.info!.config;
    const ramGb = Number(byId<HTMLInputElement>("cfg-ram")?.value ?? "4");
    const num = (id: string, fallback: number): number => {
      const value = Number.parseInt(byId<HTMLInputElement>(id)?.value ?? "", 10);
      return Number.isFinite(value) ? value : fallback;
    };

    const next: AppConfig = {
      ...cfg,
      ramMb: ramGb * 1024,
      cpuCores: Number(byId<HTMLInputElement>("cfg-cores")?.value ?? "4"),
      resolution: {
        width: num("cfg-width", cfg.resolution.width),
        height: num("cfg-height", cfg.resolution.height),
        dpi: num("cfg-dpi", cfg.resolution.dpi),
      },
      renderer: (byId<HTMLSelectElement>("cfg-renderer")?.value ?? cfg.renderer) as AppConfig["renderer"],
      accel: (byId<HTMLSelectElement>("cfg-accel")?.value ?? cfg.accel) as AppConfig["accel"],
      translationLayer: (byId<HTMLSelectElement>("cfg-translation")?.value ??
        cfg.translationLayer) as AppConfig["translationLayer"],
      adbPort: num("cfg-adb", cfg.adbPort),
    };

    try {
      await api.saveConfig(next);
      await loadInfo();
      state.configOpen = false;
      toast("配置已保存", "success");
    } catch (error) {
      toast(errorText(error), "error");
    }
    render();
  });
}

async function updateKeyMap(
  keyMap: AppConfig["keyMap"],
  persist = true,
): Promise<void> {
  const cfg = { ...state.info!.config, keyMap };
  state.info!.config = cfg;
  if (persist) {
    try {
      await api.saveConfig(cfg);
    } catch (error) {
      toast(errorText(error), "error");
    }
  }
  render();
}


function attachPlugins(): void {
  root.querySelectorAll<HTMLElement>("[data-plugin-install]").forEach((element) => {
    element.addEventListener("click", async () => {
      const id = element.dataset.pluginInstall!;
      const selected = await open({ directory: true, multiple: false, title: `安装 ${id}` });
      if (typeof selected !== "string") return;
      try {
        state.info!.plugins = await api.installPlugin(selected, false);
        toast("插件已安装", "success");
      } catch (error) {
        toast(errorText(error), "error");
      }
      render();
    });
  });

  root.querySelectorAll<HTMLElement>("[data-plugin-toggle]").forEach((element) => {
    element.addEventListener("click", async () => {
      const id = element.dataset.pluginToggle!;
      const plugin = state.info!.plugins.plugins.find((p) => p.manifest.id === id);
      if (!plugin) return;
      try {
        state.info!.plugins = await api.setPluginEnabled(id, !plugin.enabled);
        toast(plugin.enabled ? "插件已禁用" : "插件已启用");
      } catch (error) {
        toast(errorText(error), "error");
      }
      render();
    });
  });

  root.querySelectorAll<HTMLElement>("[data-plugin-remove]").forEach((element) => {
    element.addEventListener("click", async () => {
      const id = element.dataset.pluginRemove!;
      const ok = await confirm(`卸载插件 ${id}？`, { title: "卸载插件", kind: "warning" });
      if (!ok) return;
      try {
        state.info!.plugins = await api.removePlugin(id);
        toast("插件已卸载");
      } catch (error) {
        toast(errorText(error), "error");
      }
      render();
    });
  });

  on("btn-install-local", "click", async () => {
    const selected = await open({ directory: true, multiple: false, title: "选择插件目录" });
    if (typeof selected !== "string") return;
    try {
      state.info!.plugins = await api.installPlugin(selected, false);
      toast("插件已安装", "success");
    } catch (error) {
      toast(errorText(error), "error");
    }
    render();
  });
}

function attachSettings(): void {
  on("pref-locale", "change", () => {
    prefs.locale = (byId<HTMLSelectElement>("pref-locale")?.value as Locale) ?? "zh";
    savePrefs(prefs);
    render();
  });

  on("pref-theme", "change", () => {
    prefs.theme = (byId<HTMLSelectElement>("pref-theme")?.value as Theme) ?? "system";
    savePrefs(prefs);
    applyTheme(prefs.theme);
    render();
  });

  on("btn-open-data", "click", () => {
    const dir = state.info?.dirs.images;
    if (dir) void api.openPath(dir).catch((error) => toast(errorText(error), "error"));
  });

  root.querySelectorAll<HTMLElement>("[data-install]").forEach((element) => {
    element.addEventListener("click", () => {
      const kind = element.dataset.install as InstallKind | undefined;
      if (kind) void runInstall(kind);
    });
  });
}

async function runInstall(kind: InstallKind): Promise<void> {
  if (state.install[kind] !== undefined) return;
  state.install[kind] = 10;
  render();
  try {
    if (kind === "system") {
      await api.installSystemImages({ acceptLicense: true });
    } else {
      await api.saveConfig({ ...state.info!.config, translationLayer: kind });
      await api.installTranslationLayer({ kind, acceptLicense: true });
    }
    state.install[kind] = 100;
    await loadInfo();
    toast("安装完成", "success");
  } catch (error) {
    delete state.install[kind];
    toast(errorText(error), "error");
  } finally {
    window.setTimeout(() => {
      delete state.install[kind];
      if (state.tab === "settings") render();
    }, 1500);
    render();
  }
}

/* ------------------------------ Crash watch ---------------------------- */

/**
 * Ask the host to reparent QEMU's window into the emulator surface, then keep
 * it sized to that area. Failure is non-fatal: QEMU just keeps its own window.
 */
async function embedEmulator(): Promise<void> {
  try {
    const result = await api.embedEmulator();
    if (!result.embedded) {
      toast("未能嵌入模拟器窗口，已使用独立窗口", "warn");
      return;
    }
    observeSurface();
  } catch {
    /* keep the standalone window */
  }
}

function observeSurface(): void {
  const surface = byId<HTMLElement>("emulator-surface");
  if (!surface) return;
  const sync = () => {
    const rect = surface.getBoundingClientRect();
    void api
      .resizeEmbed(Math.round(rect.width), Math.round(rect.height))
      .catch(() => undefined);
  };
  sync();
  const observer = new ResizeObserver(sync);
  observer.observe(surface);
}

/**
 * Watch the emulator process. When it exits while we believed it was running,
 * copy the tail of the log and tell the user where to report it. While things
 * run normally, no log UI is shown at all.
 */
async function checkForCrash(): Promise<void> {
  if (!state.info || state.crashSeen) return;
  const wasRunning = state.startedAt !== null;
  if (!wasRunning) return;

  try {
    const status = await api.emulatorStatus();
    if (status.running) return;

    state.crashSeen = true;
    state.startedAt = null;
    await loadInfo();

    let logText = "";
    try {
      const tail = await api.tailLog("qemu", 120);
      logText = tail.content;
    } catch {
      /* log may be gone */
    }

    const report = [
      "EasyDroid crash report",
      `time: ${new Date().toISOString()}`,
      `qemu: ${state.info.environment.qemuVersion ?? "unknown"}`,
      "",
      logText.trim() || "(no log output)",
    ].join("\n");

    try {
      await navigator.clipboard.writeText(report);
      toast("模拟器崩溃，崩溃日志已复制，请前往 GitHub Issues 反馈", "error");
    } catch {
      toast("模拟器崩溃，请前往 GitHub Issues 反馈", "error");
    }
    render();
  } catch {
    /* transient */
  }
}

/* -------------------------------- Render ------------------------------- */

function render(): void {
  if (!isTauri()) {
    root.innerHTML = `<div class="grid place-items-center h-full text-zinc-500 text-[13px]">请在 EasyDroid 桌面应用中打开</div>`;
    return;
  }

  if (!state.info) {
    root.innerHTML = `<div class="grid place-items-center h-full">
      <div class="flex flex-col items-center gap-3">
        <div class="w-5 h-5 rounded-full border-2 border-zinc-700 border-t-accent animate-spin"></div>
        <p class="text-[13px] text-zinc-500">${state.bootError ? esc(state.bootError) : "正在启动…"}</p>
      </div>
    </div>`;
    return;
  }

  const pages: Record<Tab, () => string> = {
    devices: devicesPage,
    plugins: pluginsPage,
    settings: settingsPage,
    about: aboutPage,
  };

  root.innerHTML = shell(pages[state.tab]());
  if (state.configOpen) root.insertAdjacentHTML("beforeend", configModal());

  root.querySelectorAll<HTMLElement>("[data-tab]").forEach((element) => {
    element.addEventListener("click", () => {
      const tab = element.dataset.tab as Tab | undefined;
      if (!tab || tab === state.tab) return;
      state.tab = tab;
      state.configOpen = false;
      render();
    });
  });

  switch (state.tab) {
    case "devices":
      attachDevices();
      break;
    case "plugins":
      attachPlugins();
      break;
    case "settings":
      attachSettings();
      break;
  }
}

async function loadInfo(): Promise<void> {
  state.info = await api.appInfo();
}

async function boot(): Promise<void> {
  try {
    await loadInfo();
    if (state.info?.emulator.running) state.startedAt = Date.now();
    render();
    startPolling();
    void watchInstallProgress();
  } catch (error) {
    state.bootError = errorText(error);
    render();
  }
}

async function watchInstallProgress(): Promise<void> {
  try {
    await listen<{ component: string; percent: number }>("install-progress", (event) => {
      const kind = event.payload.component as InstallKind;
      if (kind in state.install || ["system", "houdini", "libndk"].includes(kind)) {
        state.install[kind] = event.payload.percent;
        if (state.tab === "settings") render();
      }
    });
  } catch {
    /* best effort */
  }
}

function startPolling(): void {
  if (state.polling) window.clearInterval(state.polling);
  state.polling = window.setInterval(() => {
    if (state.tab === "devices") {
      void checkForCrash();
      const timer = byId<HTMLElement>("uptime-timer");
      if (timer && state.startedAt) timer.textContent = uptime();
    }
    if (state.tab === "devices" && state.startedAt) render();
  }, 2000);
}

void boot();

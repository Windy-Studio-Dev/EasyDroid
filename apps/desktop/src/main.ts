// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 EasyDroid contributors

import "./styles.css";
import windystudioPoster from "./assets/windystudio-poster.png";
import windystudioLogo from "./assets/windystudio-logo.png";
import { confirm, open } from "@tauri-apps/plugin-dialog";
import { listen } from "@tauri-apps/api/event";
import { api, errorText, isTauri } from "./api";
import { icon, type IconName } from "./icons";
import { t, setLocale, type MessageKey } from "./i18n";
import { segmented } from "./settings-page";
import { logPanel, startLogPolling, stopLogPolling, setLogKind, copyLog } from "./log-panel";
import type { VirtualizationStatus, UpdateInfo } from "./types";
import {
  applyStyle,
  applyTheme,
  loadDevicePrefs,
  loadPrefs,
  saveDevicePrefs,
  savePrefs,
  watchSystemTheme,
  type Locale,
  type StylePref,
  type Theme,
} from "./prefs";
import { escapeHtml as esc, toast } from "./toast";
import type { AppConfig, AppInfo } from "./types";

type Tab = "home" | "instances" | "plugins";
type SettingsTab = "performance" | "display" | "sound" | "network" | "model" | "developer" | "other";

const app = document.querySelector<HTMLDivElement>("#app");
if (!app) throw new Error("missing #app root element");
const root = app;

const prefs = loadPrefs();
const devicePrefs = loadDevicePrefs();
setLocale(prefs.locale);
applyTheme(prefs.theme);
applyStyle(prefs.style);
watchSystemTheme(() => renderShell());

const state = {
  virtualization: null as VirtualizationStatus | null,
  tab: "home" as Tab,
  info: null as AppInfo | null,
  bootError: "",
  busy: false,
  startedAt: null as number | null,
  configOpen: false,
  bootstrap: null as { stage: string; percent: number } | null,
  polling: 0,
  crashSeen: false,
  dataLocation: null as import("./api").DataLocation | null,
  settingsSection: "performance",
  settingsTab: "performance" as SettingsTab,
  aboutOpen: false,
  aboutChecking: false,
  aboutChecked: false,
  renameTarget: null as { id: string; name: string } | null,
  managerSearch: "",
  managerView: "grid" as "grid" | "list",
  labels: {} as Record<string, string>,
  selected: [] as string[],
  logOpen: false,
  update: null as UpdateInfo | null,
  embedded: false,
  embedBusy: false,
  instances: [] as import("./types").InstanceInfo[],
  currentInstance: "default",
};

/* ------------------------------- Helpers ------------------------------- */

function byId<T extends HTMLElement>(id: string): T | null {
  return root.querySelector<T>(`#${id}`);
}

function on(id: string, type: string, handler: (event: Event) => void): void {
  byId(id)?.addEventListener(type, handler);
}

function navButton(id: Tab, name: IconName, labelKey: MessageKey): string {
  const active = state.tab === id;
  return `<button data-tab="${id}" title="${esc(t(labelKey))}" aria-label="${esc(t(labelKey))}"
    class="nav-button group relative flex items-center justify-center w-12 h-12 rounded-xl transition-all duration-200
      ${active ? "is-active" : ""}
      ${active ? "bg-accent-soft text-accent" : "text-content-muted hover:text-content hover:bg-surface-hover/60 active:scale-95"}">
    ${active ? '<span class="absolute -left-2 top-1/2 -translate-y-1/2 w-[3px] h-5 rounded-full bg-accent"></span>' : ""}
    ${icon(name, 20)}
  </button>`;
}

/**
 * Shell + page. Key mapping is deliberately *not* a tab: like MuMu, it lives on
 * the emulator window (the floating panel and the overlay), not in the app's
 * navigation. The main window only carries device management, plugins,
 * settings and about.
 */
function shell(page: string): string {
  const running = state.info?.emulator.running ?? false;
  return `
  <div class="mumu-app flex h-full">
    <aside class="app-rail w-[84px] shrink-0 flex flex-col items-center py-5 gap-1">
      <div class="rail-brand" title="EasyDroid" aria-label="EasyDroid"><span class="rail-mark">E</span></div>
      <nav class="flex flex-col items-center gap-2">
        ${navButton("home", "devices", "nav.devices")}
        ${navButton("instances", "grid", "nav.instances")}
      </nav>
      <div class="mt-auto flex flex-col items-center gap-2">
        <button class="nav-button" id="btn-sidebar-setup" title="${esc(t("about.setup"))}" aria-label="${esc(t("about.setup"))}">${icon("download", 20)}</button>
        <button class="nav-button" id="btn-sidebar-settings" title="${esc(t("mgr.settings"))}" aria-label="${esc(t("mgr.settings"))}">${icon("settings", 20)}</button>
        <button class="nav-button" id="btn-sidebar-about" title="${esc(t("about.title"))}" aria-label="${esc(t("about.title"))}">${icon("about", 20)}</button>
        <span class="rail-version" title="EasyDroid">v${esc(state.info?.appVersion ?? "")}</span>
      </div>
      <span class="mt-2 w-1.5 h-1.5 rounded-full ${running ? "bg-success" : "bg-content-faint"}"></span>
    </aside>
    <main class="app-main page-scroll">
      ${state.bootError ? `<div class="mb-4 card border-warn/30 px-4 py-3 text-[13px] text-warn">${esc(state.bootError)}</div>` : ""}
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
  return h > 0
    ? `${h}:${String(m).padStart(2, "0")}:${String(s).padStart(2, "0")}`
    : `${m}:${String(s).padStart(2, "0")}`;
}



/**
 * One-click hardware-acceleration banner.
 *
 * Rendered above the device list so a first-time user sees "your PC is ready"
 * or a single button that fixes it, instead of a WHPX ✕ buried in a status
 * line. The banner stays invisible while the probe is still running, so a slow
 * PowerShell round-trip does not make the page flash.
 */
function virtualizationBanner(): string {
  const v = state.virtualization;
  if (!v) return "";
  if (v.ready) {
    return `
  <div class="mb-4 rounded-xl border border-emerald-200 bg-emerald-50/70 px-4 py-3 flex items-center gap-3">
    <span class="text-emerald-600">${icon("check-circle", 16)}</span>
    <div class="text-[13px] text-emerald-800">
      <span class="font-medium">${esc(t("virt.ready"))}</span>
      <span class="text-emerald-700/80">${esc(t("virt.readyHint"))}</span>
    </div>
  </div>`;
  }
  if (v.rebootRequired) {
    return `
  <div class="mb-4 rounded-xl border border-amber-200 bg-amber-50/70 px-4 py-3 flex items-start gap-3">
    <span class="text-amber-600 mt-0.5">${icon("alert-triangle", 16)}</span>
    <div class="text-[13px] text-amber-900 flex-1">
      <div class="font-medium">${esc(t("virt.rebootTitle"))}</div>
      <div class="text-amber-800/80 mt-0.5">${esc(t("virt.rebootHint"))}</div>
    </div>
    <button class="btn-primary btn-sm shrink-0" id="btn-reboot">${esc(t("virt.reboot"))}</button>
  </div>`;
  }
  const items = v.problems
    .map((p) => `<li class="text-[12px] text-amber-800/90">${esc(describeVirtualizationProblem(p))}</li>`)
    .join("");
  const canFix = !v.cpuVirtualization ? false : true;
  return `
  <div class="mb-4 rounded-xl border border-amber-200 bg-amber-50/70 px-4 py-3 flex items-start gap-3">
    <span class="text-amber-600 mt-0.5">${icon("alert-triangle", 16)}</span>
    <div class="text-[13px] text-amber-900 flex-1">
      <div class="font-medium">${esc(t("virt.notReady"))}</div>
      <ul class="mt-1 space-y-0.5 list-disc list-inside">${items}</ul>
      ${canFix ? "" : `<div class="text-amber-800/80 mt-1">${esc(t("virt.biosHint"))}</div>`}
    </div>
    ${canFix ? `<button class="btn-primary btn-sm shrink-0" id="btn-fix-virt">${esc(t("virt.fix"))}</button>` : ""}
  </div>`;
}

/** Map a `code: detail` problem string to a localised sentence. */
function describeVirtualizationProblem(problem: string): string {
  const code = problem.split(":")[0]?.trim() ?? "";
  switch (code) {
    case "cpu-virtualization-off":
      return t("virt.problemCpu");
    case "hypervisor-platform-off":
      return t("virt.problemPlatform");
    case "hyper-v-off":
      return t("virt.problemHyperV");
    case "hypervisor-launch-off":
      return t("virt.problemLaunch");
    default:
      return problem;
  }
}

function managerInstances(): Array<{ id: string; label: string; running: boolean; active?: boolean }> {
  const list: Array<{ id: string; label: string; running: boolean; active?: boolean }> = state.instances.length
    ? state.instances.map(({ id, label, running, active }) => ({ id, label, running, active }))
    : [{ id: "default", label: "Primary", running: !!state.info?.emulator.running, active: true }];
  if (!list.some((item) => item.id === "default")) {
    list.unshift({ id: "default", label: "Primary", running: !!state.info?.emulator.running, active: true });
  }
  return list;
}

function deviceName(id: string, fallback: string): string {
  if (state.labels[id]) return state.labels[id];
  if (id === "default") return t("devices.name");
  return fallback;
}

function kebabMenu(id: string, name: string): string {
  return `
  <details class="device-kebab">
    <summary aria-label="menu">⋯</summary>
    <div class="device-menu">
      <button data-device-action="settings" data-device-id="${esc(id)}">${icon("sliders", 14)}${esc(t("mgr.settings"))}</button>
      <button data-device-action="clean" data-device-id="${esc(id)}">${icon("folder", 14)}${esc(t("mgr.clean"))}</button>
      <button data-device-action="rename" data-device-id="${esc(id)}" data-device-name="${esc(name)}">${icon("keyboard", 14)}${esc(t("mgr.rename"))}</button>
      <button data-device-action="duplicate" data-device-id="${esc(id)}">${icon("copy", 14)}${esc(t("mgr.duplicate"))}</button>
      <button data-device-action="backup" data-device-id="${esc(id)}">${icon("download", 14)}${esc(t("mgr.backup"))}</button>
      <button data-device-action="shortcut" data-device-id="${esc(id)}">${icon("monitor", 14)}${esc(t("mgr.shortcut"))}</button>
      <button class="is-danger" data-device-action="delete" data-device-id="${esc(id)}" data-device-name="${esc(name)}">${icon("trash", 14)}${esc(t("mgr.delete"))}</button>
    </div>
  </details>`;
}

function deviceCard(inst: { id: string; label: string; running: boolean; active?: boolean }): string {
  const cfg = state.info!.config;
  const isDefault = inst.id === "default";
  const running = inst.running;
  const name = deviceName(inst.id, inst.label);
  const power = isDefault
    ? running
      ? `<button class="device-power-btn is-running" id="btn-stop" title="${esc(t("mgr.powerOff"))}">${icon("stop", 18)}</button>`
      : `<button class="device-power-btn" id="btn-start" title="${esc(t("mgr.powerOn"))}" ${state.busy ? "disabled" : ""}>${icon("play", 18)}</button>`
    : running
      ? `<button class="device-power-btn is-running" data-card-stop="${esc(inst.id)}" title="${esc(t("mgr.powerOff"))}">${icon("stop", 18)}</button>`
      : `<button class="device-power-btn" data-card-start="${esc(inst.id)}" data-card-label="${esc(inst.label)}" title="${esc(t("mgr.powerOn"))}">${icon("play", 18)}</button>`;
  return `
  <article class="mumu-device-card ${running ? "is-running" : ""} ${inst.active ? "is-active" : ""}" data-device-name="${esc(name.toLowerCase())}" data-device-id="${esc(inst.id)}">
    <div class="device-preview">
      <img src="${windystudioPoster}" alt="" draggable="false" />
      <span class="device-status-chip ${running ? "is-running" : ""}"><span class="dot ${running ? "dot-running" : "dot-stopped"}"></span>${running ? esc(t("mgr.running")) : esc(t("mgr.stopped"))}</span>
    </div>
    <div class="device-card-main">
      <div class="device-card-top">
        <div class="device-card-title">
          <label class="device-check"><input type="checkbox" data-device-select-check="${esc(inst.id)}" /></label>
          <h3>${esc(name)}</h3>
        </div>
        <div class="device-card-tools">
          <span class="device-android-chip">${esc(t("mgr.android"))}</span>
          ${kebabMenu(inst.id, name)}
        </div>
      </div>
      <div class="device-spec-line">
        <span>${esc(t("mgr.cpu", { n: cfg.cpuCores }))}</span><i>·</i><span>${esc(t("mgr.ram", { gb: cfg.ramMb / 1024 }))}</span><i>·</i>
        <span>${esc(t("mgr.res", { res: `${cfg.resolution.width}×${cfg.resolution.height}`, dpi: cfg.resolution.dpi }))}</span>
      </div>
      <div class="device-power-wrap">
        <span class="device-power-label">${running ? esc(t("mgr.running")) : esc(t("mgr.stopped"))}${running && state.startedAt && isDefault ? ` · ${uptime()}` : ""}</span>
        ${power}
      </div>
    </div>
  </article>`;
}

function devicesPage(): string {
  const list = managerInstances();
  const cards = list.map(deviceCard).join("");
  return `
  ${state.logOpen ? logPanel() : ""}
  <header class="mumu-manager-header">
    <div class="manager-actions">
      <button class="btn-primary manager-create" id="btn-add">${icon("plus", 15)}${esc(t("mgr.create"))}</button>
      <button class="btn-ghost btn-sm" id="btn-batch">${icon("grid", 14)}${esc(t("mgr.batch"))}</button>
      <button class="btn-ghost btn-sm" id="btn-arrange">${icon("move", 14)}${esc(t("mgr.arrange"))}</button>
    </div>
    <div class="manager-tools">
      ${state.virtualization ? `<span class="manager-virt-chip ${state.virtualization.ready ? "is-ready" : ""}" title="${esc(t("virt.notReady"))}"><span class="env-dot"></span>WHPX</span>` : ""}
      <label class="manager-search">${icon("target", 15)}<input id="manager-search" type="search" placeholder="${esc(t("mgr.search"))}" value="${esc(state.managerSearch)}" /></label>
      <button class="manager-icon-btn" id="btn-view-toggle" title="${esc(t("mgr.arrange"))}">${icon(state.managerView === "grid" ? "grid" : "reports", 17)}</button>
    </div>
  </header>
  ${state.virtualization && !state.virtualization.ready ? virtualizationBanner() : ""}
  <div class="device-grid ${state.managerView === "list" ? "is-list" : ""}" id="device-grid">${cards}</div>
  <div class="manager-empty" id="manager-empty" hidden>${icon("devices", 28)}<p>${esc(t("mgr.empty"))}</p><span>${esc(t("mgr.emptyHint"))}</span></div>`;
}

/**
 * Full-window emulator view. The native crosvm window is re-parented below the
 * toolbar and paints over the placeholder; the toolbar remains part of the
 * webview so the user can fit or pop the guest back out.
 */
function emulatorShell(): string {
  const running = state.info?.emulator.running ?? false;
  const res = state.info?.config.resolution;
  const resolution = res ? `${res.width}×${res.height}` : "1280×720";
  const instanceList = state.instances.length
    ? state.instances
    : [{ id: "default", label: "Primary", running, active: true }];
  const instanceOptions = instanceList
    .map(
      (instance) =>
        `<option value="${esc(instance.id)}"${instance.id === state.currentInstance ? " selected" : ""}>${esc(instance.label)}${instance.running ? "" : " · off"}</option>`,
    )
    .join("");
  return `
  <div id="emulator-shell" class="emulator-shell">
    <header id="emulator-toolbar" class="emulator-toolbar">
      <div class="flex items-center gap-3 min-w-0">
        <span class="w-8 h-8 rounded-lg bg-accent-soft text-accent grid place-items-center shrink-0">
          ${icon("smartphone", 18)}
        </span>
        <div class="min-w-0">
          <div class="text-[13px] font-semibold truncate">${esc(t("emulator.title"))}</div>
          <div class="text-[11px] text-content-muted truncate">
            ${esc(running ? t("devices.running") : t("devices.stopped"))} · ${esc(String(resolution))}
          </div>
        </div>
      </div>
      <div class="flex items-center gap-1.5 shrink-0">
        <select id="emulator-instance-select" class="btn-ghost btn-sm" title="${esc(t("emulator.instances"))}">
          ${instanceOptions}
        </select>
        <button class="btn-ghost btn-sm" id="btn-emulator-new" title="${esc(t("emulator.newInstance"))}">+ ${esc(t("emulator.newInstance"))}</button>
        <button class="btn-ghost btn-sm" id="btn-emulator-stop-instance" title="${esc(t("emulator.stopInstance"))}">${esc(t("emulator.stopInstance"))}</button>
        <button class="btn-ghost btn-sm" id="btn-emulator-fit">${icon("monitor", 14)}${esc(t("emulator.fit"))}</button>
        <button class="btn-ghost btn-sm" id="btn-emulator-detach">${icon("close", 14)}${esc(t("emulator.detach"))}</button>
      </div>
    </header>
    <div id="emulator-surface" class="emulator-surface">
      <div class="emulator-placeholder">
        ${icon("monitor", 34)}
        <span>${esc(t("emulator.title"))}</span>
      </div>
    </div>
  </div>`;
}

function instancesPage(): string {
  const list = state.instances.length
    ? state.instances
    : [{ id: "default", label: "Primary", running: !!state.info?.emulator.running, active: true }];
  const cards = list
    .map(
      (inst) => `
    <article class="card instance-card ${inst.id === state.currentInstance ? "is-active" : ""}">
      <div class="instance-card-head">
        <div>
          <h3 class="instance-name">${esc(inst.label)}</h3>
          <p class="instance-meta">${esc(inst.id)} · ${inst.running ? esc(t("instances.running")) : esc(t("instances.stopped"))}</p>
        </div>
        <span class="badge"><span class="dot ${inst.running ? "dot-running" : "dot-stopped"}"></span>${inst.running ? esc(t("instances.running")) : esc(t("instances.stopped"))}</span>
      </div>
      <div class="instance-actions">
        <button class="btn-primary btn-sm" data-instance-switch="${esc(inst.id)}">${esc(t("instances.switch"))}</button>
        <button class="btn-ghost btn-sm" data-instance-stop="${esc(inst.id)}">${esc(t("instances.stop"))}</button>
      </div>
    </article>`,
    )
    .join("");
  return `
  <header class="page-header">
    <div class="page-heading">
      <h1 class="page-title title-gradient">${esc(t("instances.title"))}</h1>
      <p class="page-subtitle">${esc(t("instances.hint"))}</p>
    </div>
    <div class="page-actions">
      <button class="btn-primary btn-sm" id="instances-new">${icon("plus", 14)}${esc(t("instances.new"))}</button>
    </div>
  </header>
  <div class="instance-grid">${cards}</div>`;
}

function dashboardStepper(name: string, value: number, min: number, max: number, step: number, unit: string): string {
  return `
    <div class="stepper">
      <button class="stepper-btn" data-stepper="${esc(name)}" data-delta="${-step}">−</button>
      <input class="stepper-input" data-stepper-input="${esc(name)}" type="number" min="${min}" max="${max}" step="${step}" value="${value}" />
      <span class="stepper-unit">${esc(unit)}</span>
      <button class="stepper-btn" data-stepper="${esc(name)}" data-delta="${step}">+</button>
    </div>`;
}


/** Inline emulator configuration lives on Home instead of a separate Settings page. */
const SETTINGS_TABS: Array<{ id: SettingsTab; icon: IconName; key: MessageKey }> = [
  { id: "performance", icon: "sliders", key: "settings.tabPerf" },
  { id: "display", icon: "monitor", key: "settings.tabDisplay" },
  { id: "sound", icon: "keyboard", key: "settings.tabSound" },
  { id: "network", icon: "plug", key: "settings.tabNetwork" },
  { id: "model", icon: "smartphone", key: "settings.tabModel" },
  { id: "developer", icon: "terminal", key: "settings.tabDev" },
  { id: "other", icon: "settings", key: "settings.tabOther" },
];

function settingRow(iconName: IconName, title: string, desc: string, control: string): string {
  return `
  <div class="mumu-setting-row">
    <span class="mumu-setting-icon">${icon(iconName, 16)}</span>
    <div class="mumu-setting-text">
      <div class="mumu-setting-title">${esc(title)}</div>
      ${desc ? `<div class="mumu-setting-desc">${esc(desc)}</div>` : ""}
    </div>
    <div class="mumu-setting-control">${control}</div>
  </div>`;
}

function switchControl(key: string, checked: boolean): string {
  return `<label class="mumu-switch"><input type="checkbox" data-device-toggle="${esc(key)}" ${checked ? "checked" : ""}/><span class="mumu-switch-track"></span></label>`;
}

function selectControl(key: string, value: string, options: Array<[string, string]>): string {
  const opts = options
    .map(([v, label]) => `<option value="${esc(v)}"${v === value ? " selected" : ""}>${esc(label)}</option>`)
    .join("");
  return `<select class="input mumu-select" data-device-select="${esc(key)}">${opts}</select>`;
}

function textControl(key: string, value: string, placeholder = ""): string {
  return `<input class="input mumu-input" data-device-input="${esc(key)}" value="${esc(value)}" placeholder="${esc(placeholder)}" />`;
}

function settingsTabContent(tab: SettingsTab): string {
  const cfg = state.info!.config;
  const dp = devicePrefs;
  const res = `${cfg.resolution.width}x${cfg.resolution.height}`;
  if (tab === "performance") {
    return `
      ${settingRow("monitor", t("settings.gpuRenderer"), t("settings.gpuRendererHint"), segmented("renderer", [
        { value: "angle", label: "ANGLE (GLES)" },
        { value: "vulkan", label: "Vulkan" },
        { value: "software", label: t("renderer.software") },
      ], cfg.renderer))}
      ${settingRow("sliders", t("settings.perfMode"), "", selectControl("performanceMode", dp.performanceMode, [
        ["balanced", t("settings.modeBalanced")],
        ["high", t("settings.modeHigh")],
        ["save", t("settings.modeSave")],
      ]))}
      ${settingRow("prompt", t("config.cpuCores") + " / " + t("config.memory"), "", `${dashboardStepper("cpu_cores", cfg.cpuCores ?? 4, 1, Math.max(8, navigator.hardwareConcurrency), 1, t("settings.cores"))} ${dashboardStepper("memory_mb", cfg.ramMb ?? 4096, 1024, 16384, 512, "MB")}`)}
      ${settingRow("target", t("settings.nvidia"), t("settings.nvidiaHint"), switchControl("nvidiaHighPerf", dp.nvidiaHighPerf))}
      ${settingRow("refresh", t("settings.smartMem"), t("settings.smartMemHint"), switchControl("smartMemory", dp.smartMemory))}
      ${settingRow("monitor", t("settings.fps"), t("settings.fpsHint"), selectControl("fps", String(dp.fps), [["30", "30 FPS"], ["60", "60 FPS"], ["90", "90 FPS"], ["120", "120 FPS"]]))}
    `;
  }
  if (tab === "display") {
    return `
      ${settingRow("monitor", t("settings.resolution"), "", segmented("resolution", [
        { value: "1280x720", label: "1280×720" },
        { value: "1024x576", label: "1024×576" },
        { value: "1600x900", label: "1600×900" },
        { value: "1920x1080", label: "1920×1080" },
      ], res))}
      ${settingRow("sliders", t("settings.density"), "", dashboardStepper("density", cfg.resolution.dpi ?? 320, 120, 640, 20, "dpi"))}
      ${settingRow("monitor", t("settings.fps"), t("settings.fpsHint"), selectControl("fps", String(dp.fps), [["30", "30 FPS"], ["60", "60 FPS"], ["90", "90 FPS"], ["120", "120 FPS"]]))}
      ${settingRow("monitor", t("settings.gpuRenderer"), t("settings.gpuRendererHint"), segmented("renderer", [
        { value: "angle", label: "ANGLE (GLES)" },
        { value: "vulkan", label: "Vulkan" },
        { value: "software", label: t("renderer.software") },
      ], cfg.renderer))}
    `;
  }
  if (tab === "sound") {
    return `
      ${settingRow("keyboard", t("settings.soundBg"), t("settings.soundBgHint"), switchControl("soundBackground", dp.soundBackground))}
      ${settingRow("keyboard", t("settings.soundDuck"), t("settings.soundDuckHint"), switchControl("soundDuck", dp.soundDuck))}
      ${settingRow("keyboard", t("settings.mic"), "", selectControl("mic", dp.mic, [["default", t("settings.defaultInput")]]))}
      ${settingRow("keyboard", t("settings.speaker"), "", selectControl("speaker", dp.speaker, [["default", t("settings.defaultOutput")]]))}
    `;
  }
  if (tab === "network") {
    return `
      ${settingRow("plug", t("settings.netMode"), "", selectControl("networkMode", dp.networkMode, [["nat", t("settings.netNat")], ["bridge", t("settings.netBridge")], ["off", t("settings.netOff")]]))}
      ${settingRow("plug", t("settings.proxy"), "", textControl("proxy", dp.proxy, t("settings.proxyPh")))}
      ${settingRow("plug", t("config.adbEnabled"), "", segmented("adb_enabled", [
        { value: "on", label: t("settings.enable") },
        { value: "off", label: t("settings.disable") },
      ], cfg.adbEnabled ? "on" : "off"))}
    `;
  }
  if (tab === "model") {
    return `
      ${settingRow("smartphone", t("settings.brand"), "", textControl("brand", dp.brand))}
      ${settingRow("smartphone", t("settings.model"), "", textControl("model", dp.model))}
      ${settingRow("smartphone", t("settings.deviceName"), "", textControl("deviceName", dp.deviceName))}
      ${settingRow("smartphone", t("settings.imei"), "", textControl("imei", dp.imei, t("settings.notSet")))}
      ${settingRow("smartphone", t("settings.phone"), "", textControl("phone", dp.phone, t("settings.notSet")))}
      ${settingRow("monitor", t("settings.gpuModel"), "", textControl("gpuModel", dp.gpuModel))}
    `;
  }
  if (tab === "developer") {
    return `
      ${settingRow("terminal", t("settings.root"), t("settings.rootHint"), switchControl("root", dp.root))}
      ${settingRow("plug", t("settings.usbDebug"), t("settings.usbDebugHint"), switchControl("usbDebug", dp.usbDebug))}
      ${settingRow("plug", t("settings.wirelessAdb"), "", switchControl("wirelessAdb", dp.wirelessAdb))}
      ${settingRow("target", t("settings.showTouches"), "", switchControl("showTouches", dp.showTouches))}
      ${settingRow("sliders", t("config.adbPort"), "", dashboardStepper("adb_port", cfg.adbPort ?? 5555, 1024, 65535, 1, ""))}
    `;
  }
  return `
    ${settingRow("refresh", t("settings.fastBoot"), t("settings.fastBootHint"), switchControl("fastBoot", dp.fastBoot))}
    ${settingRow("grid", t("settings.keepAlive"), "", switchControl("keepAlive", dp.keepAlive))}
    ${settingRow("folder", t("settings.fileAssoc"), t("settings.fileAssocHint"), switchControl("fileAssoc", dp.fileAssoc))}
    ${settingRow("smartphone", t("settings.usbConnect"), "", switchControl("usbConnect", dp.usbConnect))}
    ${settingRow("terminal", t("settings.exitAction"), "", selectControl("exitAction", dp.exitAction, [["ask", t("settings.exitAsk")], ["shutdown", t("settings.exitShutdown")], ["background", t("settings.exitBackground")]]))}
    ${settingRow("settings", t("settings.language"), "", segmented("locale", [{ value: "zh", label: "简体中文" }, { value: "en", label: "English" }], prefs.locale))}
    ${settingRow("settings", t("settings.theme"), "", segmented("theme", [{ value: "system", label: t("settings.themeSystem") }, { value: "dark", label: t("settings.themeDark") }, { value: "light", label: t("settings.themeLight") }], prefs.theme))}
    ${settingRow("settings", t("settings.style"), t("settings.styleHint"), segmented("style", [{ value: "auto", label: t("settings.styleAuto") }, { value: "material", label: "Material" }, { value: "fluent", label: "Fluent" }, { value: "liquid", label: t("settings.styleLiquid") }], prefs.style))}
    ${settingRow("settings", t("settings.timezone"), "", selectControl("timezone", dp.timezone, [["Asia/Shanghai", t("settings.tzChina")], ["UTC", t("settings.tzUtc")]]))}
  `;
}

function configModal(): string {
  const active = SETTINGS_TABS.find((tab) => tab.id === state.settingsTab) ?? SETTINGS_TABS[0];
  const tabs = SETTINGS_TABS.map(
    (tab) =>
      `<button class="mumu-settings-tab ${tab.id === active.id ? "is-active" : ""}" data-settings-tab="${esc(tab.id)}">${icon(tab.icon, 15)}<span>${esc(t(tab.key))}</span></button>`,
  ).join("");
  return `
  <div class="modal-backdrop mumu-modal-backdrop" id="modal-backdrop">
    <div class="mumu-settings-modal" role="dialog" aria-label="${esc(t("mgr.settingsTitle"))}">
      <header class="mumu-settings-header">
        <span class="mumu-settings-title">${esc(t("mgr.settingsTitle"))}</span>
        <button class="icon-btn" id="cfg-close" aria-label="${esc(t("common.close"))}">${icon("close", 16)}</button>
      </header>
      <div class="mumu-settings-layout">
        <nav class="mumu-settings-nav">${tabs}</nav>
        <section class="mumu-settings-pane">
          <h1 class="mumu-settings-heading">${esc(t(active.key))}</h1>
          <div class="mumu-settings-list">${settingsTabContent(active.id)}</div>
          <footer class="mumu-settings-foot">${esc(t("settings.summary"))}</footer>
        </section>
      </div>
    </div>
  </div>`;
}

function aboutModal(): string {
  const u = state.update;
  const updateText = state.aboutChecking
    ? t("about.checking")
    : u?.available
      ? t("update.available", { version: u.latestVersion })
      : state.aboutChecked
        ? t("about.upToDate")
        : "";
  return `
  <div class="modal-backdrop mumu-modal-backdrop" id="about-backdrop">
    <div class="mumu-about-modal" role="dialog" aria-label="${esc(t("about.title"))}">
      <header class="mumu-settings-header">
        <span class="mumu-settings-title">${esc(t("about.title"))}</span>
        <button class="icon-btn" id="about-close" aria-label="${esc(t("common.close"))}">${icon("close", 16)}</button>
      </header>
      <div class="mumu-about-body">
        <img class="mumu-about-logo" src="${windystudioLogo}" alt="" />
        <div class="mumu-about-name">Easy<span>Droid</span></div>
        <div class="mumu-about-version">${esc(t("about.version"))} ${esc(state.info?.appVersion ?? "")}</div>
        <div class="mumu-about-update-text">${esc(updateText)}</div>
        <button class="btn-primary btn-sm" id="about-check-update" ${state.aboutChecking ? "disabled" : ""}>
          ${icon("refresh", 14)}${esc(state.aboutChecking ? t("about.checking") : t("about.checkUpdate"))}
        </button>
        <button class="btn-ghost btn-sm" id="about-setup">${icon("download", 14)}${esc(t("about.setup"))}</button>
        ${u?.available ? `<button class="btn-ghost btn-sm" id="btn-open-release">${esc(t("update.download"))}</button>` : ""}
        <div class="mumu-about-links">
          <button data-about-link="website">${esc(t("about.website"))}</button>
          <button data-about-link="repo">${esc(t("about.repo"))}</button>
          <button data-about-link="issue">${esc(t("about.issue"))}</button>
          <button id="about-plugins">${esc(t("about.plugins"))}</button>
        </div>
      </div>
    </div>
  </div>`;
}

function renameModal(): string {
  const target = state.renameTarget!;
  return `
  <div class="modal-backdrop mumu-modal-backdrop" id="rename-backdrop">
    <form class="mumu-rename-modal" id="rename-form">
      <h2 class="mumu-settings-heading">${esc(t("mgr.rename"))}</h2>
      <p class="mumu-rename-hint">${esc(t("mgr.renamePrompt"))}</p>
      <input class="input mumu-input" id="rename-input" value="${esc(target.name)}" autocomplete="off" />
      <div class="mumu-rename-actions">
        <button type="button" class="btn-ghost" id="rename-cancel">${esc(t("config.cancel"))}</button>
        <button type="submit" class="btn-primary" id="rename-save">${esc(t("config.save"))}</button>
      </div>
    </form>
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
            <span class="chip !bg-success-soft !text-success">${esc(t("plugins.installed"))}</span>
          </div>
          <p class="text-[12px] text-content-muted mt-1">${esc(plugin.manifest.description ?? plugin.manifest.id)}</p>
          <div class="flex flex-wrap gap-1 mt-2">
            ${plugin.manifest.permissions.map((p) => `<span class="chip">${esc(p.replace(/_/g, " "))}</span>`).join("")}
          </div>
        </div>
        <div class="flex flex-col gap-1">
          <button class="btn-ghost btn-sm" data-plugin-toggle="${esc(plugin.manifest.id)}">${esc(plugin.enabled ? t("plugins.disable") : t("plugins.enable"))}</button>
          <button class="btn-danger btn-sm" data-plugin-remove="${esc(plugin.manifest.id)}">${esc(t("plugins.uninstall"))}</button>
        </div>
      </div>`,
    )
    .join("");

  const broken = catalog.broken
    .map(
      (entry) => `
      <div class="card p-4 border-danger/30">
        <p class="text-[13px] text-danger">${esc(entry.dir)}</p>
        <p class="text-[12px] text-content-muted mt-1">${esc(entry.error)}</p>
      </div>`,
    )
    .join("");

  const empty = !installed && !broken;

  return `
  <header class="page-header">
    <div class="page-heading">
      <h1 class="page-title">${esc(t("plugins.title"))}</h1>
      <p class="page-subtitle">${esc(
        t("plugins.hint", { dir: "Plugins/" }),
      )}</p>
    </div>
    <div class="page-actions">
      <button class="btn-ghost btn-sm" id="btn-install-local">${icon("import", 14)}${esc(t("plugins.installFromFolder"))}</button>
    </div>
  </header>

  ${
    empty
      ? `<div class="card p-10 flex flex-col items-center justify-center text-center gap-3">
           <div class="w-12 h-12 grid place-items-center rounded-xl bg-surface-hover text-content-faint">
             ${icon("plugins", 24)}
           </div>
           <div>
             <p class="text-[14px] font-medium text-content">${esc(t("plugins.empty"))}</p>
             <p class="text-[12.5px] text-content-muted mt-1">${esc(t("plugins.emptyHint"))}</p>
           </div>
         </div>`
      : `<div class="grid grid-cols-1 lg:grid-cols-2 gap-3">${installed}${broken}</div>`
  }`;
}

/** Progress panel shown on the device card while components download. */


/* ------------------------------- Handlers ------------------------------ */

function attachDevices(): void {
  const homeSelect = byId<HTMLSelectElement>("home-instance-select");
  if (homeSelect) homeSelect.addEventListener("change", () => void switchInstance(homeSelect.value));
  on("home-new-instance", "click", () => void startAnotherInstance());
  void refreshInstanceList();

  on("btn-start", "click", async () => {
    if (state.busy) return;
    state.busy = true;
    renderShell();
    try {
      const env = state.info!.environment;
      // The emulator package is not optional: upstream QEMU cannot boot these
      // images under WHPX. The ARM translation layer is baked into the system
      // image by CI, so a separate download is no longer required here.
      if (!env.qemuPresent || !env.systemImagePresent) {
        await bootstrapComponents();
      }
      const started = await api.startEmulator();
      state.currentInstance = "default";
      void refreshInstanceList();
      state.startedAt = Date.now();
      state.logOpen = true;
      startLogPolling();
      state.crashSeen = false;
      await loadInfo();
      if (!started.gpuAccelerated) {
        // Be explicit: this build has no virglrenderer, so ANGLE/Vulkan fell
        // back to a plain virtio adapter.
        toast(
          t("devices.gpuDowngraded", { device: started.displayDevice }),
          "warn",
        );
      }
      toast(t("devices.started"), "success");
      // crosvm first: put the guest straight into the app. Only the QEMU
      // fallback (no crosvm window to embed) needs the legacy display overlay.
      void (async () => {
        if (!(await embedEmulator(false))) await openDisplay();
      })();
    } catch (error) {
      // The host returns QEMU's own error text when it exits immediately.
      toast(errorText(error), "error");
    } finally {
      state.busy = false;
      renderShell();
    }
  });

  on("btn-stop", "click", async () => {
    if (state.busy) return;
    state.busy = true;
    renderShell();
    try {
      await api.detachEmulatorWindow().catch(() => undefined);
      state.embedded = false;
      await api.closeDisplay().catch(() => undefined);
      await api.stopEmulator();
      state.startedAt = null;
      await loadInfo();
      toast(t("devices.stoppedToast"));
    } catch (error) {
      toast(errorText(error), "error");
    } finally {
      state.busy = false;
      renderShell();
    }
  });

  const openSettings = () => {
    state.aboutOpen = false;
    state.settingsTab = "performance";
    state.configOpen = true;
    renderShell();
  };
  on("btn-configure", "click", openSettings);
  on("btn-add", "click", () => void startAnotherInstance());
  on("btn-batch", "click", () => toast(t("mgr.batchHint")));
  on("btn-arrange", "click", () => toast(t("mgr.arrangeHint")));
  on("btn-view-toggle", "click", () => {
    state.managerView = state.managerView === "grid" ? "list" : "grid";
    renderShell();
  });

  const applyManagerFilter = () => {
    const q = state.managerSearch.trim().toLowerCase();
    let shown = 0;
    root.querySelectorAll<HTMLElement>(".mumu-device-card").forEach((card) => {
      const match = !q || (card.dataset.deviceName ?? "").includes(q);
      card.hidden = !match;
      if (match) shown++;
    });
    const empty = byId<HTMLElement>("manager-empty");
    if (empty) empty.hidden = shown > 0;
  };
  const search = byId<HTMLInputElement>("manager-search");
  search?.addEventListener("input", () => {
    state.managerSearch = search.value;
    applyManagerFilter();
  });
  applyManagerFilter();

  root.querySelectorAll<HTMLElement>("[data-card-start]").forEach((el) => {
    el.addEventListener("click", async () => {
      const id = el.dataset.cardStart!;
      const label = el.dataset.cardLabel ?? id;
      try {
        await api.startEmulatorInstance(id, label);
        await refreshInstanceList();
        await switchInstance(id);
        await loadInfo();
        renderShell();
      } catch (error) {
        toast(errorText(error), "error");
      }
    });
  });
  root.querySelectorAll<HTMLElement>("[data-card-stop]").forEach((el) => {
    el.addEventListener("click", async () => {
      try {
        await api.stopEmulatorInstance(el.dataset.cardStop!);
        await refreshInstanceList();
        await loadInfo();
        renderShell();
      } catch (error) {
        toast(errorText(error), "error");
      }
    });
  });
  root.querySelectorAll<HTMLElement>("[data-device-select-check]").forEach((el) => {
    el.addEventListener("change", () => {
      const id = (el as HTMLInputElement).dataset.deviceSelectCheck!;
      const box = el as HTMLInputElement;
      if (box.checked) {
        if (!state.selected.includes(id)) state.selected.push(id);
      } else {
        state.selected = state.selected.filter((item) => item !== id);
      }
    });
  });
  root.querySelectorAll<HTMLElement>("[data-device-action]").forEach((el) => {
    el.addEventListener("click", async (event) => {
      event.preventDefault();
      event.stopPropagation();
      const action = el.dataset.deviceAction!;
      const id = el.dataset.deviceId ?? "default";
      const current = el.dataset.deviceName ?? deviceName(id, id);
      (el.closest("details") as HTMLDetailsElement | null)?.removeAttribute("open");
      if (action === "settings") {
        openSettings();
      } else if (action === "rename") {
        state.renameTarget = { id, name: current };
        renderShell();
      } else if (action === "delete") {
        const ok = await confirm(t("mgr.deleteConfirm", { name: current }), {
          title: t("mgr.delete"),
          kind: "warning",
        });
        if (ok) toast(t("mgr.deleteSoon"));
      } else {
        toast(t("mgr.soon"));
      }
    });
  });

  on("home-instance-select", "change", (event) => {
    const id = (event.target as HTMLSelectElement).value;
    if (id && id !== state.currentInstance) {
      void switchInstance(id).then(() => renderShell());
    }
  });

  on("btn-import", "click", async () => {
    const selected = await open({
      multiple: false,
      title: t("devices.import"),
      filters: [{ name: "JSON", extensions: ["json"] }],
    });
    if (typeof selected === "string") toast(t("devices.importSoon"), "warn");
  });

  on("btn-open-display", "click", () => void openDisplay());
  on("btn-key-panel", "click", () => void openKeyPanel());

}

async function openDisplay(): Promise<void> {
  try {
    const result = await api.openDisplay();
    if (!result.launched) toast(result.message, "warn");
  } catch (error) {
    toast(errorText(error), "error");
  }
}

/** Open the MuMu-style setup wizard window (setup.html). */
async function openSetupWindow(): Promise<void> {
  try {
    await api.openSetupWindow();
  } catch (error) {
    toast(errorText(error), "error");
  }
}

/** Open the MuMu-style floating panel anchored to the device window. */
async function openKeyPanel(): Promise<void> {
  try {
    await api.showKeyPanel();
  } catch (error) {
    toast(errorText(error), "error");
  }
}

function attachSidebar(): void {
  on("btn-sidebar-setup", "click", () => void openSetupWindow());
  on("btn-sidebar-settings", "click", () => {
    state.aboutOpen = false;
    state.configOpen = true;
    renderShell();
  });
  on("btn-sidebar-about", "click", () => {
    state.configOpen = false;
    state.aboutOpen = true;
    renderShell();
  });
}

function attachModal(): void {
  const close = () => {
    state.configOpen = false;
    renderShell();
  };
  const backdrop = byId<HTMLDivElement>("modal-backdrop");
  backdrop?.addEventListener("click", (event) => {
    if (event.target === backdrop) close();
  });
  on("cfg-close", "click", close);

  root.querySelectorAll<HTMLElement>("[data-settings-tab]").forEach((el) => {
    el.addEventListener("click", () => {
      state.settingsTab = el.dataset.settingsTab as SettingsTab;
      renderShell();
    });
  });

  root.querySelectorAll<HTMLInputElement>("[data-device-toggle]").forEach((el) => {
    el.addEventListener("change", () => {
      (devicePrefs as unknown as Record<string, unknown>)[el.dataset.deviceToggle!] = el.checked;
      saveDevicePrefs(devicePrefs);
    });
  });

  root.querySelectorAll<HTMLSelectElement>("[data-device-select]").forEach((el) => {
    el.addEventListener("change", async () => {
      const key = el.dataset.deviceSelect!;
      if (key === "fps") devicePrefs.fps = Number(el.value);
      else (devicePrefs as unknown as Record<string, unknown>)[key] = el.value;
      saveDevicePrefs(devicePrefs);
      if (key === "performanceMode") {
        const presets: Record<string, { cpuCores: number; ramMb: number }> = {
          balanced: { cpuCores: 4, ramMb: 4096 },
          high: { cpuCores: 8, ramMb: 8192 },
          save: { cpuCores: 2, ramMb: 2048 },
        };
        const preset = presets[el.value];
        if (preset) {
          try {
            state.info!.config = await api.saveConfig({ ...state.info!.config, ...preset });
          } catch (error) {
            toast(errorText(error), "error");
          }
        }
        renderShell();
        return;
      }
      toast(t("config.saved"), "success");
    });
  });

  root.querySelectorAll<HTMLInputElement>("[data-device-input]").forEach((el) => {
    el.addEventListener("change", () => {
      (devicePrefs as unknown as Record<string, unknown>)[el.dataset.deviceInput!] = el.value;
      saveDevicePrefs(devicePrefs);
      toast(t("config.saved"), "success");
    });
  });
}

function attachAbout(): void {
  const close = () => {
    state.aboutOpen = false;
    renderShell();
  };
  const backdrop = byId<HTMLDivElement>("about-backdrop");
  backdrop?.addEventListener("click", (event) => {
    if (event.target === backdrop) close();
  });
  on("about-close", "click", close);
  on("about-setup", "click", () => void openSetupWindow());
  on("about-check-update", "click", async () => {
    state.aboutChecking = true;
    state.aboutOpen = true;
    renderShell();
    try {
      state.update = await api.checkForUpdate();
    } catch {
      toast(t("about.checkFailed"), "error");
    } finally {
      state.aboutChecking = false;
      state.aboutChecked = true;
      renderShell();
    }
  });
  on("about-plugins", "click", () => {
    state.aboutOpen = false;
    state.tab = "plugins";
    renderShell();
  });
  on("btn-open-release", "click", async () => {
    const url = state.update?.releaseUrl;
    if (url) await api.openUrl(url).catch((error) => toast(errorText(error), "error"));
  });
  root.querySelectorAll<HTMLElement>("[data-about-link]").forEach((el) => {
    el.addEventListener("click", async () => {
      const url =
        el.dataset.aboutLink === "issue"
          ? "https://github.com/Windy-Xiaofei/EasyDroid/issues/new"
          : el.dataset.aboutLink === "repo"
            ? "https://github.com/Windy-Xiaofei/EasyDroid"
            : "https://github.com/Windy-Xiaofei/EasyDroid";
      await api.openUrl(url).catch((error) => toast(errorText(error), "error"));
    });
  });
}

function attachRename(): void {
  const target = state.renameTarget;
  if (!target) return;
  const close = () => {
    state.renameTarget = null;
    renderShell();
  };
  const backdrop = byId<HTMLDivElement>("rename-backdrop");
  backdrop?.addEventListener("click", (event) => {
    if (event.target === backdrop) close();
  });
  on("rename-cancel", "click", close);
  const form = byId<HTMLFormElement>("rename-form");
  form?.addEventListener("submit", (event) => {
    event.preventDefault();
    const value = byId<HTMLInputElement>("rename-input")?.value.trim();
    if (value) {
      state.labels[target.id] = value;
      toast(t("mgr.renameDone"), "success");
    }
    state.renameTarget = null;
    renderShell();
  });
}

function attachPlugins(): void {
  root.querySelectorAll<HTMLElement>("[data-plugin-toggle]").forEach((element) => {
    element.addEventListener("click", async () => {
      const id = element.dataset.pluginToggle!;
      const plugin = state.info!.plugins.plugins.find((p) => p.manifest.id === id);
      if (!plugin) return;
      try {
        state.info!.plugins = await api.setPluginEnabled(id, !plugin.enabled);
        toast(plugin.enabled ? t("plugins.disabledToast") : t("plugins.enabledToast"));
      } catch (error) {
        toast(errorText(error), "error");
      }
      renderShell();
    });
  });

  root.querySelectorAll<HTMLElement>("[data-plugin-remove]").forEach((element) => {
    element.addEventListener("click", async () => {
      const id = element.dataset.pluginRemove!;
      const ok = await confirm(t("plugins.uninstallConfirm", { id }), {
        title: t("plugins.uninstallTitle"),
        kind: "warning",
      });
      if (!ok) return;
      try {
        state.info!.plugins = await api.removePlugin(id);
        toast(t("plugins.removedToast"));
      } catch (error) {
        toast(errorText(error), "error");
      }
      renderShell();
    });
  });

  on("btn-install-local", "click", async () => {
    const selected = await open({ directory: true, multiple: false, title: t("plugins.installFromFolder") });
    if (typeof selected !== "string") return;
    try {
      state.info!.plugins = await api.installPlugin(selected, false);
      toast(t("plugins.installedToast"), "success");
    } catch (error) {
      toast(errorText(error), "error");
    }
    renderShell();
  });
}

function attachSettings(): void {
  on("pref-locale", "change", () => {
    prefs.locale = (byId<HTMLSelectElement>("pref-locale")?.value as Locale) ?? "zh";
    savePrefs(prefs);
    setLocale(prefs.locale);
    renderShell();
  });

  on("pref-theme", "change", () => {
    prefs.theme = (byId<HTMLSelectElement>("pref-theme")?.value as Theme) ?? "system";
    savePrefs(prefs);
    applyTheme(prefs.theme);
    renderShell();
  });

  on("btn-open-data", "click", () => {
    const dir = state.info?.dirs.images;
    if (dir) void api.openPath(dir).catch((error) => toast(errorText(error), "error"));
  });

  on("btn-move-data", "click", () => void moveDataDir());
  on("btn-reset-data", "click", () => void resetDataDir());
}

/**
 * Move the data directory (images alone are several gigabytes) to a folder the
 * user picks, then tell them a restart is needed: the running process keeps its
 * original paths.
 */
async function moveDataDir(): Promise<void> {
  const selected = await open({
    directory: true,
    multiple: false,
    title: t("settings.moveDataTitle"),
  });
  if (typeof selected !== "string") return;
  if (state.info?.emulator.running) {
    toast(t("settings.stopFirst"), "warn");
    return;
  }
  toast(t("settings.movingData"));
  try {
    state.dataLocation = await api.relocateDataDir(selected);
    toast(t("settings.movedData", { path: state.dataLocation.root }), "success");
    renderShell();
  } catch (error) {
    toast(errorText(error), "error");
  }
}

async function resetDataDir(): Promise<void> {
  try {
    state.dataLocation = await api.resetDataDir();
    toast(t("settings.resetDone"), "success");
    renderShell();
  } catch (error) {
    toast(errorText(error), "error");
  }
}

/**
 * First-run bootstrap: download the system image and ARM compatibility layer
 * with visible progress, then continue to the actual boot.
 */
async function bootstrapComponents(): Promise<void> {
  state.bootstrap = { stage: t("common.bootstrap"), percent: 2 };
  renderShell();
  try {
    await api.bootstrap();
    state.bootstrap = { stage: t("common.bootstrapDone"), percent: 100 };
    await loadInfo();
  } finally {
    window.setTimeout(() => {
      state.bootstrap = null;
      renderShell();
    }, 900);
    renderShell();
  }
}

/* ------------------------------ Crash watch ---------------------------- */

async function checkForCrash(): Promise<void> {
  if (!state.info || state.crashSeen) return;
  if (state.startedAt === null) return;

  try {
    const status = await api.emulatorStatus();
    if (status.running) return;

    state.crashSeen = true;
    state.startedAt = null;
    // The native child window is gone; do not leave the empty emulator
    // overlay covering the crash toast / device page.
    if (state.embedded) {
      state.embedded = false;
      await api.detachEmulatorWindow().catch(() => undefined);
      await api.closeDisplay().catch(() => undefined);
    }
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
      toast(t("devices.crash"), "error");
    } catch {
      toast(t("devices.crashNoClipboard"), "error");
    }
    renderShell();
  } catch {
    /* transient */
  }
}

/* -------------------------------- Render ------------------------------- */

/**
 * Rebuild the shell and the active page.
 *
 * This is only called for *structural* changes (tab switch, device start/stop,
 * configuration saved). Interactive state inside a page is updated in place by
 * its own handlers, because replacing `innerHTML` on every click resets the
 * scroll position — which is exactly what made the old key-map editor jump to
 * the top on every click.
 */
function renderShell(): void {
  if (!isTauri()) {
    root.innerHTML = `<div class="grid place-items-center h-full text-content-muted text-[13px]">${esc(t("app.requiresDesktop"))}</div>`;
    return;
  }

  if (!state.info) {
    root.innerHTML = `<div class="grid place-items-center h-full">
      <div class="flex flex-col items-center gap-3">
        <div class="w-5 h-5 rounded-full border-2 border-surface-border border-t-accent animate-spin"></div>
        <p class="text-[13px] text-content-muted">${esc(state.bootError ? state.bootError : t("app.loading"))}</p>
      </div>
    </div>`;
    return;
  }

  // Preserve the scroll offset across a re-render; without this, a status
  // refresh while the user is reading further down would still jump.
  const previousScroll = root.querySelector<HTMLElement>(".page-scroll")?.scrollTop ?? 0;

  const pages: Record<Tab, () => string> = {
    home: devicesPage,
    instances: instancesPage,
    plugins: pluginsPage,
  };

  root.innerHTML = shell(pages[state.tab]());
  if (state.embedded) root.insertAdjacentHTML("beforeend", emulatorShell());
  if (state.configOpen) root.insertAdjacentHTML("beforeend", configModal());
  if (state.aboutOpen) root.insertAdjacentHTML("beforeend", aboutModal());
  if (state.renameTarget) root.insertAdjacentHTML("beforeend", renameModal());

  const scroller = root.querySelector<HTMLElement>(".page-scroll");
  if (scroller && previousScroll > 0) scroller.scrollTop = previousScroll;

  root.querySelectorAll<HTMLElement>("[data-tab]").forEach((element) => {
    element.addEventListener("click", () => {
      const tab = element.dataset.tab as Tab | undefined;
      if (!tab || tab === state.tab) return;
      state.tab = tab;
      state.configOpen = false;
      state.aboutOpen = false;
      renderShell();
    });
  });

  switch (state.tab) {
    case "home":
      attachDevices();
      attachEmbed();
      attachVirtualization();
      attachLogPanel();
      attachSettings();
      break;
    case "instances":
      attachInstances();
      attachVirtualization();
      attachLogPanel();
      break;
    case "plugins":
      attachPlugins();
      attachLogPanel();
      attachSettings();
      break;
  }

  attachSidebar();
  attachSettingsPage();
  if (state.configOpen) attachModal();
  if (state.aboutOpen) attachAbout();
  if (state.renameTarget) attachRename();
  if (state.embedded) attachEmulatorShell();
}

async function loadInfo(): Promise<void> {
  state.info = await api.appInfo();
}

/**
 * Wire the one-click virtualization banner.
 *
 * Two buttons: the fix (runs DISM + bcdedit elevated) and, after a fix has
 * staged features, a reboot prompt. Both re-probe afterwards so the banner
 * always reflects reality rather than what we hoped the command did.
 */
/**
 * Wire the settings page: category rail, segmented controls and steppers.
 *
 * All three mutate `state` first and persist afterwards, so the UI stays
 * responsive while the config round-trip is in flight.
 */
function attachSettingsPage(): void {
  root.querySelectorAll<HTMLElement>("[data-settings-section]").forEach((el) => {
    el.addEventListener("click", () => {
      state.settingsSection = el.dataset.settingsSection!;
      renderShell();
    });
  });

  root.querySelectorAll<HTMLElement>("[data-segmented]").forEach((el) => {
    el.addEventListener("click", async () => {
      const group = el.dataset.segmented!;
      const value = el.dataset.value!;
      const config = { ...state.info!.config } as Record<string, unknown>;
      if (group === "locale") {
        setLocale(value as Locale);
        savePrefs({ ...prefs, locale: value as Locale });
        renderShell();
        return;
      }
      if (group === "theme") {
        applyTheme(value as Theme);
        savePrefs({ ...prefs, theme: value as Theme });
        renderShell();
        return;
      }
      if (group === "style") {
        applyStyle(value as StylePref);
        savePrefs({ ...prefs, style: value as StylePref });
        renderShell();
        return;
      }
      if (group === "accel") config.accel = value;
      else if (group === "renderer") config.renderer = value;
      else if (group === "resolution") {
        const cur = config.resolution as { width: number; height: number; dpi?: number };
        const [width, height] = value.split("x").map(Number);
        config.resolution = { width, height, dpi: cur?.dpi ?? 320 };
      }
      else if (group === "orientation") config.orientation = value;
      else if (group === "vsync") config.vsync = value === "on";
      else if (group === "adb_enabled") config.adbEnabled = value === "on";
      else return;
      try {
        state.info!.config = await api.saveConfig(config as unknown as AppConfig);
        toast(t("config.saved"), "success");
      } catch (error) {
        toast(errorText(error), "error");
      }
      renderShell();
    });
  });

  root.querySelectorAll<HTMLElement>("[data-stepper]").forEach((el) => {
    el.addEventListener("click", () => {
      const name = el.dataset.stepper!;
      const delta = Number(el.dataset.delta ?? "0");
      const input = root.querySelector<HTMLInputElement>(`[data-stepper-input="${name}"]`);
      if (!input) return;
      const next = Number(input.value) + delta;
      const min = Number(input.min || "0");
      const max = Number(input.max || "999999");
      input.value = String(Math.min(max, Math.max(min, next)));
      void commitStepper(name, Number(input.value));
    });
  });

  root.querySelectorAll<HTMLInputElement>("[data-stepper-input]").forEach((input) => {
    input.addEventListener("change", () => {
      void commitStepper(input.dataset.stepperInput!, Number(input.value));
    });
  });
}

/** Persist a stepper change; shared by the buttons and direct input. */
async function commitStepper(name: string, value: number): Promise<void> {
  if (!Number.isFinite(value)) return;
  const config = { ...state.info!.config } as Record<string, unknown>;
  if (name === "cpu_cores") config.cpuCores = value;
  else if (name === "memory_mb") config.ramMb = value;
  else if (name === "adb_port") config.adbPort = value;
  else if (name === "fps") config.frameRate = value;
  else if (name === "density") {
    const cur = config.resolution as { width: number; height: number; dpi?: number };
    config.resolution = { width: cur.width, height: cur.height, dpi: value };
  }
  else return;
  try {
    state.info!.config = await api.saveConfig(config as unknown as AppConfig);
    toast(t("config.saved"), "success");
  } catch (error) {
    toast(errorText(error), "error");
  }
}

/**
 * Wire the log panel: stream tabs, follow toggle, copy and close.
 *
 * The panel is opened automatically when the emulator starts, so the very
 * first thing a user sees after pressing Start is evidence that something is
 * happening.
 */
/**
 * Embed the emulator's native window into the app window.
 *
 * crosvm paints the guest into its own Win32 window; re-parenting it makes the
 * device look like part of EasyDroid instead of a stray top-level window.
 * Detaching on stop matters: a child window whose parent's message loop is
 * going away behaves badly.
 */
function attachInstances(): void {
  on("instances-new", "click", () => void startAnotherInstance());
  root.querySelectorAll<HTMLElement>("[data-instance-switch]").forEach((el) => {
    el.addEventListener("click", async () => {
      await switchInstance(el.dataset.instanceSwitch!);
      renderShell();
    });
  });
  root.querySelectorAll<HTMLElement>("[data-instance-stop]").forEach((el) => {
    el.addEventListener("click", async () => {
      try {
        await api.stopEmulatorInstance(el.dataset.instanceStop!);
        await refreshInstanceList();
        await loadInfo();
        renderShell();
      } catch (error) {
        toast(errorText(error), "error");
      }
    });
  });
  void refreshInstanceList();
}

function attachEmbed(): void {
  on("btn-embed", "click", () => void embedEmulator(true));
}

let embedResizeBound = false;

/** Physical pixels occupied by the emulator toolbar (CSS px × DPR). */
function emulatorToolbarTop(): number {
  const toolbar = byId<HTMLElement>("emulator-toolbar");
  const cssHeight = toolbar?.getBoundingClientRect().height ?? 56;
  return Math.max(0, Math.round(cssHeight * window.devicePixelRatio));
}

/**
 * Show the emulator screen and re-parent the crosvm window into it.
 *
 * `showError` is false for the automatic path after Start: a QEMU build (or a
 * slow window) should fall back to the ordinary UI without a scary toast.
 */
async function embedEmulator(showError: boolean, targetPid?: number): Promise<boolean> {
  if (state.embedBusy) return state.embedded;
  state.embedBusy = true;
  state.embedded = true;
  renderShell();
  // Let the overlay/toolbar exist before measuring its height.
  await new Promise<void>((resolve) => requestAnimationFrame(() => requestAnimationFrame(() => resolve())));
  const top = emulatorToolbarTop();
  const pid =
    targetPid ??
    (state.currentInstance === "default"
      ? (state.info?.emulator.pid ?? undefined)
      : state.instances.find((instance) => instance.id === state.currentInstance)?.pid ??
        undefined);
  try {
    const result = await api.embedEmulatorWindow(top, pid);
    if (showError) {
      toast(t("devices.embedOk", { w: result.width, h: result.height }), "success");
    }
    return true;
  } catch (error) {
    state.embedded = false;
    renderShell();
    if (showError) toast(errorText(error), "error");
    return false;
  } finally {
    state.embedBusy = false;
  }
}

function ensureEmbedResizeListener(): void {
  if (embedResizeBound) return;
  embedResizeBound = true;
  window.addEventListener("resize", () => {
    if (!state.embedded) return;
    void api.resizeEmulatorWindow(emulatorToolbarTop()).catch(() => undefined);
  });
}

/** Wire the toolbar of the embedded emulator view. */
function attachEmulatorShell(): void {
  ensureEmbedResizeListener();
  void refreshInstanceList();

  const select = byId<HTMLSelectElement>("emulator-instance-select");
  if (select) {
    select.addEventListener("change", () => {
      void switchInstance(select.value);
    });
  }

  on("btn-emulator-new", "click", () => {
    void startAnotherInstance();
  });
  on("btn-emulator-stop-instance", "click", () => {
    void stopCurrentInstance();
  });

  on("btn-emulator-fit", "click", async () => {
    try {
      const result = await api.resizeEmulatorWindow(emulatorToolbarTop());
      toast(t("devices.embedOk", { w: result.width, h: result.height }), "success");
    } catch (error) {
      toast(errorText(error), "error");
    }
  });

  on("btn-emulator-detach", "click", async () => {
    try {
      await api.detachEmulatorWindow();
    } catch (error) {
      toast(errorText(error), "error");
    } finally {
      state.embedded = false;
      renderShell();
    }
  });
}

async function refreshInstanceList(): Promise<void> {
  try {
    state.instances = await api.listEmulatorInstances();
    const active = state.instances.find((instance) => instance.active);
    if (active) state.currentInstance = active.id;
  } catch {
    // The toolbar still shows the default entry when the list is unavailable.
    return;
  }
  const options = state.instances
    .map(
      (instance) =>
        `<option value="${esc(instance.id)}"${instance.id === state.currentInstance ? " selected" : ""}>${esc(instance.label)}${instance.running ? "" : " · off"}</option>`,
    )
    .join("");
  root.querySelectorAll<HTMLSelectElement>("#emulator-instance-select, #home-instance-select").forEach((select) => {
    select.innerHTML = options;
  });
}

async function switchInstance(id: string): Promise<void> {
  const instance = state.instances.find((item) => item.id === id);
  if (!instance) return;
  state.currentInstance = id;
  try {
    await api.selectEmulatorInstance(id);
    if (instance.pid) {
      state.embedBusy = true;
      try {
        await api.embedEmulatorWindow(emulatorToolbarTop(), instance.pid);
      } finally {
        state.embedBusy = false;
      }
    }
  } catch (error) {
    toast(errorText(error), "error");
  }
}

async function startAnotherInstance(): Promise<void> {
  try {
    await api.startEmulatorInstance();
    await refreshInstanceList();
    const active = state.instances.find((instance) => instance.active);
    if (active?.pid) await switchInstance(active.id);
    toast(t("emulator.newInstance"), "success");
  } catch (error) {
    toast(errorText(error), "error");
  }
}

async function stopCurrentInstance(): Promise<void> {
  try {
    if (state.currentInstance === "default") {
      await api.stopEmulator();
    } else {
      await api.stopEmulatorInstance(state.currentInstance);
    }
    state.currentInstance = "default";
    await api.selectEmulatorInstance("default").catch(() => undefined);
    await refreshInstanceList();
    const primary = state.instances.find((instance) => instance.id === "default");
    if (primary?.pid) {
      await api.embedEmulatorWindow(emulatorToolbarTop(), primary.pid).catch(() => undefined);
    } else {
      await api.detachEmulatorWindow().catch(() => undefined);
      state.embedded = false;
      renderShell();
    }
    await loadInfo();
  } catch (error) {
    toast(errorText(error), "error");
  }
}


function attachLogPanel(): void {
  root.querySelectorAll<HTMLElement>("[data-log-kind]").forEach((el) => {
    el.addEventListener("click", () => {
      setLogKind(el.dataset.logKind as "qemu" | "serial");
      renderShell();
    });
  });

  on("log-follow", "click", () => {
    const btn = byId("log-follow");
    const body = byId("log-body");
    if (!btn || !body) return;
    // Toggle: sticky-to-bottom vs. stay where the user scrolled.
    const atBottom = body.scrollTop + body.clientHeight >= body.scrollHeight - 8;
    btn.classList.toggle("is-active", atBottom);
  });

  on("log-copy", "click", () => void copyLog());

  on("log-close", "click", () => {
    state.logOpen = false;
    stopLogPolling();
    renderShell();
  });
}

function attachVirtualization(): void {
  on("btn-fix-virt", "click", async () => {
    try {
      state.virtualization = await api.enableVirtualization();
      toast(t("virt.fixed"), "success");
    } catch (error) {
      toast(errorText(error), "error");
    }
    renderShell();
  });

  on("btn-reboot", "click", async () => {
    const ok = await confirm(t("virt.rebootConfirm"), { title: t("virt.reboot"), kind: "warning" });
    if (!ok) return;
    try {
      await api.restartComputer();
    } catch (error) {
      toast(errorText(error), "error");
    }
  });
}

async function boot(): Promise<void> {
  try {
    await loadInfo();
    if (state.info?.emulator.running) state.startedAt = Date.now();
    // Best effort: the settings page shows storage details from this.
    void api
      .dataLocation()
      .then((location) => {
        state.dataLocation = location;
        if (state.tab === "home") renderShell();
      })
      .catch(() => undefined);
    renderShell();
    if (
      state.info &&
      (!state.info.environment.systemImagePresent || !state.info.environment.qemuPresent)
    ) {
      // First run / missing runtime: bring up the dedicated setup wizard.
      window.setTimeout(() => void openSetupWindow(), 650);
    }
    if (state.info?.emulator.running) {
      // Reattach a session that outlived the previous UI process.
      window.setTimeout(() => {
        if (!state.embedded) void embedEmulator(false);
      }, 800);
    }
    startPolling();
    void watchInstallProgress();
    // Hardware acceleration is the difference between "usable" and "unusable",
    // so probe it on every launch and surface the result as a banner. Async:
    // the probe shells out to PowerShell and must not delay the first paint.
    // Update check runs last and is entirely optional: offline users see
    // nothing, and a slow GitHub never delays the first paint.
    void api
      .checkForUpdate()
      .then((u) => {
        state.update = u;
        if (u?.available && state.tab === "home") renderShell();
      })
      .catch(() => undefined);
    void api
      .checkVirtualization()
      .then((v) => {
        state.virtualization = v;
        if (state.tab === "home") renderShell();
      })
      .catch(() => undefined);
  } catch (error) {
    state.bootError = errorText(error);
    renderShell();
  }
}

async function watchInstallProgress(): Promise<void> {
  try {
    await listen<{ component: string; stage: string; percent: number }>(
      "install-progress",
      (event) => {
        if (!state.bootstrap) return;
        const { component, stage, percent } = event.payload;
        state.bootstrap = {
          stage: stage === "done" ? t("common.bootstrapDone") : `${component} · ${stage}`,
          percent: Math.max(state.bootstrap.percent, percent),
        };
        // Update the panel in place instead of re-rendering the page.
        const label = root.querySelector<HTMLElement>(".bootstrap-panel span");
        if (label) label.textContent = state.bootstrap.stage;
        const bar = root.querySelector<HTMLElement>(".bootstrap-panel .bg-gradient-to-r");
        if (bar) bar.style.width = `${state.bootstrap.percent}%`;
      },
    );
  } catch {
    /* best effort */
  }
}

function startPolling(): void {
  if (state.polling) window.clearInterval(state.polling);
  state.polling = window.setInterval(() => {
    if (state.tab === "home" || state.tab === "instances" || state.embedded) {
      void checkForCrash();
    }
    // The uptime chip is patched directly: re-rendering on a timer would fight
    // the user's scrolling.
    const timer = byId<HTMLElement>("uptime-timer");
    if (timer && state.startedAt) timer.textContent = uptime();
  }, 2000);
}

void boot();

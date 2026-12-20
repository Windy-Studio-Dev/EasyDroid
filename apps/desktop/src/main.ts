// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 EasyDroid contributors

import "./styles.css";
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
  loadPrefs,
  savePrefs,
  watchSystemTheme,
  type Locale,
  type StylePref,
  type Theme,
} from "./prefs";
import { escapeHtml as esc, toast } from "./toast";
import type { AppConfig, AppInfo } from "./types";

type Tab = "home" | "instances" | "plugins";

const app = document.querySelector<HTMLDivElement>("#app");
if (!app) throw new Error("missing #app root element");
const root = app;

const prefs = loadPrefs();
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
  <div class="flex h-full">
    <aside class="app-rail w-[84px] shrink-0 flex flex-col items-center py-5 gap-1">
      <div class="rail-brand" title="EasyDroid" aria-label="EasyDroid"><span class="rail-mark">E</span></div>
      <nav class="flex flex-col items-center gap-2">
        ${navButton("home", "devices", "nav.home")}
        ${navButton("instances", "grid", "nav.instances")}
        ${navButton("plugins", "plugins", "nav.plugins")}
      </nav>
      <div class="mt-auto flex flex-col items-center gap-2">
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

function deviceStatus(): { dot: string; label: string } {
  if (state.busy) return { dot: "dot-starting", label: t("devices.startingStatus") };
  if (state.info?.emulator.running) return { dot: "dot-running", label: t("devices.running") };
  if (!state.info?.environment.systemImagePresent) {
    return { dot: "dot-stopped", label: t("devices.install") };
  }
  return { dot: "dot-stopped", label: t("devices.stopped") };
}

function rendererLabel(value: AppConfig["renderer"]): string {
  switch (value) {
    case "angle":
      return t("renderer.angle");
    case "vulkan":
      return t("renderer.vulkan");
    default:
      return t("renderer.software");
  }
}

/**
 * The device card. The emulator picture is *not* here: the device opens in its
 * own window, and the key-mapping floating panel is anchored to that window.
 */
function deviceCard(): string {
  const info = state.info!;
  const cfg = info.config;
  const running = info.emulator.running;
  const status = deviceStatus();

  return `
  <article class="device-card card p-5 transition-all duration-200 hover:border-surface-border-strong">
    <div class="flex items-start gap-4">
      <div class="device-badge ${running ? "device-badge-on" : ""}">
        ${icon("smartphone", 22)}
      </div>
      <div class="flex-1 min-w-0">
        <div class="flex items-center gap-2">
          <h3 class="text-[15px] font-semibold text-content truncate">${esc(t("devices.name"))}</h3>
          <span class="badge"><span class="dot ${status.dot}"></span>${esc(status.label)}</span>
          <span class="chip font-mono" id="uptime-timer" data-started="${state.startedAt ?? ""}">${uptime()}</span>
        </div>
        <p class="text-[12px] text-content-muted mt-0.5">${esc(t("devices.os"))}</p>
        <div class="flex flex-wrap gap-1.5 mt-3">
          <span class="chip">${esc(t("devices.ram", { gb: cfg.ramMb / 1024 }))}</span>
          <span class="chip">${esc(t("devices.cores", { n: cfg.cpuCores }))}</span>
          <span class="chip">${cfg.resolution.width}×${cfg.resolution.height}</span>
          <span class="chip">${esc(rendererLabel(cfg.renderer))}</span>
        </div>
      </div>
    </div>
    ${displayPanel()}
    ${bootstrapPanel()}
    <div class="flex items-center gap-1.5 mt-4">
      <button class="btn-primary flex-1" id="btn-start" ${running || state.busy ? "disabled" : ""}>
        ${icon("play", 14)}${esc(state.busy ? t("devices.starting") : t("devices.start"))}
      </button>
      <button class="btn-ghost" id="btn-stop" ${!running || state.busy ? "disabled" : ""}>${icon("stop", 14)}${esc(t("devices.stop"))}</button>
      <button class="btn-ghost" id="btn-configure">${icon("sliders", 14)}${esc(t("devices.configure"))}</button>
    </div>
  </article>`;
}

/**
 * While the emulator runs, this row is the only display affordance in the
 * main window: the device shows in QEMU's own SDL window, and this panel shows
 * the adb channel state and the key-mapping entry point. Everything else
 * happens over the device window, exactly like MuMu.
 */
function displayPanel(): string {
  const env = state.info!.environment;
  const cfg = state.info!.config;
  const running = state.info!.emulator.running;
  if (!running) return "";

  const adbText = cfg.adbEnabled
    ? env.adb.present
      ? env.adb.deviceOnline
        ? `${env.adb.serial} · online`
        : `${env.adb.serial} · ${t("keymap.adbOffline")}`
      : t("keymap.noAdb")
    : t("devices.adbOff");

  return `
  <div class="display-panel mt-4 rounded-xl border border-surface-border bg-surface-base p-3">
    <div class="flex items-center gap-2 flex-wrap">
      <span class="flex items-center gap-1.5 text-[12.5px] font-medium text-content">
        ${icon("monitor", 14)}${esc(t("devices.display"))}
      </span>
      <span class="chip">QEMU</span>
      <span class="ml-auto flex items-center gap-1.5">
        <button class="btn-ghost btn-sm" id="btn-open-display">${icon("monitor", 13)}${esc(t("devices.openDisplay"))}</button>
        <button class="btn-primary btn-sm" id="btn-key-panel">${icon("keymap", 13)}${esc(t("devices.keyPanel"))}</button>
      </span>
    </div>
    <p class="text-[11.5px] text-content-faint mt-2 leading-relaxed">
      ${cfg.adbEnabled ? icon("plug", 11) : icon("plug-off", 11)}
      ${esc(adbText)}
    </p>
  </div>`;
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

function devicesPage(): string {
  const env = state.info!.environment;
  const envOk = env.qemuPresent && env.systemImagePresent;
  const instanceList = state.instances.length
    ? state.instances
    : [{ id: "default", label: "Primary", running: state.info!.emulator.running, active: true }];
  const instanceOptions = instanceList
    .map(
      (instance) =>
        `<option value="${esc(instance.id)}"${instance.id === state.currentInstance ? " selected" : ""}>${esc(instance.label)}${instance.running ? "" : " · off"}</option>`,
    )
    .join("");

  return `
  ${updateBanner()}
  ${state.logOpen ? logPanel() : ""}
  <header class="page-header">
    <div class="page-heading">
      <h1 class="page-title title-gradient">${esc(t("dashboard.title"))}</h1>
      <p class="page-subtitle">${esc(envOk ? t("devices.envReady") : t("devices.noImage"))}</p>
      <div class="env-chips">
        <span class="env-chip ${env.qemuPresent ? "" : "is-off"}"><span class="env-dot"></span>QEMU</span>
        <span class="env-chip ${env.whpxLibraryPresent ? "" : "is-off"}"><span class="env-dot"></span>WHPX</span>
        <span class="env-chip ${env.adb.present ? "" : "is-off"}"><span class="env-dot"></span>adb</span>
      </div>
    </div>
    <div class="page-actions">
      <button class="btn-ghost btn-sm" id="home-new-instance">${icon("plus", 14)}${esc(t("instances.new"))}</button>
      <select id="home-instance-select" class="instance-select" title="${esc(t("dashboard.currentInstance"))}">
        ${instanceOptions}
      </select>
      <details class="appearance-menu">
        <summary class="btn-ghost btn-sm">${icon("palette", 14)}${esc(t("dashboard.appearance"))}</summary>
        <div class="appearance-menu-panel">
          <div class="appearance-row"><span>${esc(t("settings.language"))}</span>${segmented(
            "locale",
            [
              { value: "zh", label: "简体中文" },
              { value: "en", label: "English" },
            ],
            prefs.locale,
          )}</div>
          <div class="appearance-row"><span>${esc(t("settings.theme"))}</span>${segmented(
            "theme",
            [
              { value: "system", label: t("settings.themeSystem") },
              { value: "dark", label: t("settings.themeDark") },
              { value: "light", label: t("settings.themeLight") },
            ],
            prefs.theme,
          )}</div>
          <div class="appearance-row"><span>${esc(t("settings.style"))}</span>${segmented(
            "style",
            [
              { value: "auto", label: t("settings.styleAuto") },
              { value: "material", label: t("settings.styleMaterial") },
              { value: "fluent", label: t("settings.styleFluent") },
              { value: "liquid", label: t("settings.styleLiquid") },
            ],
            prefs.style,
          )}</div>
        </div>
      </details>
      <button class="btn-ghost btn-sm" id="btn-embed">${icon("monitor", 14)}${esc(t("devices.embed"))}</button>
      <button class="btn-ghost btn-sm" id="btn-import">${icon("import", 14)}${esc(t("devices.import"))}</button>
      <button class="btn-primary btn-sm" id="btn-add">${icon("plus", 14)}${esc(t("devices.add"))}</button>
    </div>
  </header>
  <div class="dashboard-grid">
    ${deviceCard()}
    ${configPanel()}
  </div>`;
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

function dashboardRow(label: string, control: string, hint?: string): string {
  return `
  <div class="settings-row">
    <div class="settings-row-label">
      <div class="settings-row-title">${esc(label)}</div>
      ${hint ? `<div class="settings-row-hint">${esc(hint)}</div>` : ""}
    </div>
    <div class="settings-row-control">${control}</div>
  </div>`;
}

/** Inline emulator configuration lives on Home instead of a separate Settings page. */
function configPanel(): string {
  const cfg = state.info!.config;
  const res = `${cfg.resolution.width}x${cfg.resolution.height}`;
  return `
  <section class="card sim-config" id="sim-config">
    <div class="sim-config-head">
      <div>
        <h2 class="settings-title">${esc(t("dashboard.configTitle"))}</h2>
        <p class="settings-subtitle">${esc(t("dashboard.configHint"))}</p>
      </div>
      <div class="env-chips">
        <span class="env-chip ${state.virtualization?.ready ? "" : "is-off"}"><span class="env-dot"></span>WHPX</span>
        <span class="env-chip"><span class="env-dot"></span>crosvm</span>
        <span class="env-chip"><span class="env-dot"></span>gfxstream</span>
      </div>
    </div>
    <section>
      <h3 class="section-title"><span class="section-dot bg-accent"></span>${esc(t("settings.secPerformance"))}</h3>
      <div class="space-y-4">
        ${dashboardRow(t("config.cpuCores"), dashboardStepper("cpu_cores", cfg.cpuCores ?? 4, 1, Math.max(8, navigator.hardwareConcurrency), 1, t("settings.cores")))}
        ${dashboardRow(t("config.memory"), dashboardStepper("memory_mb", cfg.ramMb ?? 4096, 1024, 16384, 512, "MB"))}
        ${dashboardRow(t("config.accel"), segmented("accel", [{ value: "whpx", label: t("config.accelWhpx") }, { value: "tcg", label: t("config.accelTcg") }], cfg.accel))}
      </div>
    </section>
    <section>
      <h3 class="section-title"><span class="section-dot bg-info"></span>${esc(t("settings.secDisplay"))}</h3>
      <div class="space-y-4">
        ${dashboardRow(t("settings.resolution"), segmented("resolution", [{ value: "1280x720", label: "1280×720" }, { value: "1024x576", label: "1024×576" }, { value: "1600x900", label: "1600×900" }, { value: "1920x1080", label: "1920×1080" }], res))}
        ${dashboardRow(t("settings.density"), dashboardStepper("density", cfg.resolution.dpi ?? 320, 120, 640, 20, "dpi"))}
        ${dashboardRow(t("config.renderer"), segmented("renderer", [{ value: "angle", label: "ANGLE (GLES)" }, { value: "vulkan", label: "Vulkan" }, { value: "software", label: t("renderer.software") }], cfg.renderer))}
      </div>
    </section>
    <section>
      <h3 class="section-title"><span class="section-dot bg-success"></span>${esc(t("settings.secNetwork"))}</h3>
      <div class="space-y-4">
        ${dashboardRow(t("config.adbEnabled"), segmented("adb_enabled", [{ value: "on", label: t("settings.enable") }, { value: "off", label: t("settings.disable") }], cfg.adbEnabled ? "on" : "off"))}
        ${state.virtualization && !state.virtualization.ready ? virtualizationBanner() : ""}
      </div>
    </section>
    <div class="sim-config-foot"><span class="text-[11.5px] text-content-faint">${esc(t("config.saved"))} · ${esc(t("config.title"))}</span></div>
  </section>`;
}

/* ------------------------------ Configure ------------------------------ */

function configModal(): string {
  const cfg = state.info!.config;
  const ramGb = cfg.ramMb / 1024;

  return `
  <div class="modal-backdrop" id="modal-backdrop">
    <div class="modal">
      <div class="flex items-center justify-between">
        <h2 class="text-[16px] font-semibold">${esc(t("config.title"))}</h2>
        <button class="icon-btn" id="cfg-cancel">${icon("close", 16)}</button>
      </div>

      <section>
        <h3 class="section-title"><span class="section-dot bg-accent"></span>${esc(t("config.performance"))}</h3>
        <div class="space-y-4 mt-3">
          <div>
            <div class="flex items-baseline justify-between mb-2">
              <label class="field-label mb-0">${esc(t("config.ram"))}</label>
              <span class="text-[13px] font-medium text-content" id="cfg-ram-value">${esc(
                t("config.ramValue", {
                  gb: ramGb,
                  recommended: ramGb === 4 ? t("config.recommended") : "",
                }),
              )}</span>
            </div>
            <input class="range" id="cfg-ram" type="range" min="1" max="16" step="1" value="${ramGb}" />
          </div>
          <div>
            <div class="flex items-baseline justify-between mb-2">
              <label class="field-label mb-0">${esc(t("config.cores"))}</label>
              <span class="text-[13px] font-medium text-content" id="cfg-cores-value">${esc(
                t("config.coresValue", {
                  n: cfg.cpuCores,
                  recommended: cfg.cpuCores === 4 ? t("config.recommended") : "",
                }),
              )}</span>
            </div>
            <input class="range" id="cfg-cores" type="range" min="1" max="16" step="1" value="${cfg.cpuCores}" />
          </div>
          <div>
            <label class="field-label">${esc(t("config.accel"))}</label>
            <select class="input" id="cfg-accel">
              <option value="whpx" ${cfg.accel === "whpx" ? "selected" : ""}>${esc(t("config.accelWhpx"))}</option>
              <option value="tcg" ${cfg.accel === "tcg" ? "selected" : ""}>${esc(t("config.accelTcg"))}</option>
            </select>
          </div>
        </div>
      </section>

      <section>
        <h3 class="section-title"><span class="section-dot bg-info"></span>${esc(t("config.graphics"))}</h3>
        <div class="mt-3">
          <label class="field-label">${esc(t("config.renderer"))}</label>
          <select class="input" id="cfg-renderer">
            <option value="angle" ${cfg.renderer === "angle" ? "selected" : ""}>${esc(t("config.rendererAngle"))}</option>
            <option value="vulkan" ${cfg.renderer === "vulkan" ? "selected" : ""}>${esc(t("config.rendererVulkan"))}</option>
            <option value="software" ${cfg.renderer === "software" ? "selected" : ""}>${esc(t("config.rendererSoftware"))}</option>
          </select>
        </div>
        <div class="grid grid-cols-3 gap-3 mt-3">
          <div><label class="field-label">${esc(t("config.width"))}</label><input class="input" id="cfg-width" type="number" value="${cfg.resolution.width}" /></div>
          <div><label class="field-label">${esc(t("config.height"))}</label><input class="input" id="cfg-height" type="number" value="${cfg.resolution.height}" /></div>
          <div><label class="field-label">${esc(t("config.dpi"))}</label><input class="input" id="cfg-dpi" type="number" value="${cfg.resolution.dpi}" /></div>
        </div>
      </section>

      <section>
        <h3 class="section-title"><span class="section-dot bg-warn"></span>${esc(t("config.system"))}</h3>
        <p class="text-[12px] text-content-muted leading-relaxed mb-3">${esc(t("config.translationBundledHint"))}</p>
        <div class="mt-3">
          <label class="flex items-center gap-2 text-[12.5px] text-content-muted cursor-pointer">
            <input type="checkbox" id="cfg-adb-enabled" ${cfg.adbEnabled ? "checked" : ""} />
            ${esc(t("config.adbEnabled"))}
          </label>
          <p class="text-[11.5px] text-content-faint mt-1.5 leading-relaxed">${esc(t("config.adbEnabledHint"))}</p>
        </div>
        <div class="mt-3 ${cfg.adbEnabled ? "" : "opacity-50 pointer-events-none"}" id="cfg-adb-row">
          <label class="field-label">${esc(t("config.adbPort"))}</label>
          <input class="input" id="cfg-adb" type="number" value="${cfg.adbPort}" ${cfg.adbEnabled ? "" : "disabled"} />
        </div>
      </section>

      <section>
        <h3 class="section-title"><span class="section-dot bg-success"></span>${esc(t("config.storage"))}</h3>
        <div class="mt-3">
          <label class="flex items-center gap-2 text-[12.5px] text-content-muted cursor-pointer">
            <input type="checkbox" id="cfg-storage-auto" ${cfg.storage.userDataMb === 0 ? "checked" : ""} />
            ${esc(t("config.storageAuto"))}
          </label>
          <p class="text-[11.5px] text-content-faint mt-1.5 leading-relaxed">${esc(t("config.storageAutoHint"))}</p>
        </div>
        <div class="mt-3 ${cfg.storage.userDataMb === 0 ? "opacity-50 pointer-events-none" : ""}" id="cfg-userdata-row">
          <div class="flex items-baseline justify-between mb-2">
            <label class="field-label mb-0">${esc(t("config.userData"))}</label>
            <span class="text-[13px] font-medium text-content" id="cfg-userdata-value">${esc(
              cfg.storage.userDataMb === 0
                ? t("config.storageAutoValue")
                : t("config.userDataValue", { gb: Math.round((cfg.storage.userDataMb / 1024) * 10) / 10 }),
            )}</span>
          </div>
          <input class="range" id="cfg-userdata" type="range" min="6144" max="65536" step="1024" value="${cfg.storage.userDataMb || 6144}" ${cfg.storage.userDataMb === 0 ? "disabled" : ""} />
          <p class="text-[11.5px] text-content-faint mt-1.5">${esc(t("config.userDataHint"))}</p>
        </div>
      </section>

      <div class="flex justify-end gap-2 pt-1">
        <button class="btn-ghost" id="cfg-close">${esc(t("config.cancel"))}</button>
        <button class="btn-primary" id="cfg-save">${esc(t("config.save"))}</button>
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
function bootstrapPanel(): string {
  const job = state.bootstrap;
  if (!job) return "";

  return `
  <div class="bootstrap-panel">
    <div class="flex items-center justify-between gap-3 mb-2">
      <span class="text-[12.5px] text-content">${esc(job.stage)}</span>
      <span class="text-[12px] font-mono text-content-muted">${job.percent}%</span>
    </div>
    <div class="h-1.5 rounded-full bg-surface-base overflow-hidden">
      <div class="h-full rounded-full bg-gradient-to-r from-accent to-info transition-all duration-300"
           style="width:${job.percent}%"></div>
    </div>
  </div>`;
}

function updateBanner(): string {
  const u = state.update;
  if (!u?.available) return "";
  return `
  <div class="update-banner">
    <span class="update-banner-icon">${icon("download", 16)}</span>
    <span class="update-banner-text">${esc(t("update.available", { version: u.latestVersion }))}</span>
    <button class="btn-primary btn-sm" id="btn-open-release">${esc(t("update.download"))}</button>
  </div>`;
}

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

  on("btn-configure", "click", () => {
    document.getElementById("sim-config")?.scrollIntoView({ behavior: "smooth", block: "start" });
  });

  on("btn-add", "click", () => {
    document.getElementById("sim-config")?.scrollIntoView({ behavior: "smooth", block: "start" });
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

  attachModal();
}

async function openDisplay(): Promise<void> {
  try {
    const result = await api.openDisplay();
    if (!result.launched) toast(result.message, "warn");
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

function attachModal(): void {
  const backdrop = byId<HTMLDivElement>("modal-backdrop");
  backdrop?.addEventListener("click", (event) => {
    if (event.target === backdrop) {
      state.configOpen = false;
      renderShell();
    }
  });

  const close = () => {
    state.configOpen = false;
    renderShell();
  };
  on("cfg-cancel", "click", close);
  on("cfg-close", "click", close);

  // Toggling the adb channel disables the port field, so the two can never
  // disagree (an adb port that is not forwarded is meaningless).
  const adbEnabled = byId<HTMLInputElement>("cfg-adb-enabled");
  const adbRow = byId<HTMLElement>("cfg-adb-row");
  const adbInput = byId<HTMLInputElement>("cfg-adb");
  const syncAdbRow = () => {
    const on = adbEnabled?.checked ?? true;
    if (adbRow) adbRow.classList.toggle("opacity-50", !on);
    adbRow?.classList.toggle("pointer-events-none", !on);
    if (adbInput) adbInput.disabled = !on;
  };
  adbEnabled?.addEventListener("change", syncAdbRow);
  syncAdbRow();

  const ram = byId<HTMLInputElement>("cfg-ram");
  ram?.addEventListener("input", () => {
    const label = byId<HTMLElement>("cfg-ram-value");
    const gb = Number(ram.value);
    if (label) {
      label.textContent = t("config.ramValue", {
        gb,
        recommended: gb === 4 ? t("config.recommended") : "",
      });
    }
  });

  const cores = byId<HTMLInputElement>("cfg-cores");
  cores?.addEventListener("input", () => {
    const label = byId<HTMLElement>("cfg-cores-value");
    const value = Number(cores.value);
    if (label) {
      label.textContent = t("config.coresValue", {
        n: value,
        recommended: value === 4 ? t("config.recommended") : "",
      });
    }
  });

  // Partition sizing: "automatic" disables the slider, and moving it clears the
  // checkbox so the two controls can never contradict each other.
  const autoStorage = byId<HTMLInputElement>("cfg-storage-auto");
  const userData = byId<HTMLInputElement>("cfg-userdata");
  const userDataRow = byId<HTMLElement>("cfg-userdata-row");
  const syncUserData = () => {
    const automatic = autoStorage?.checked ?? true;
    const label = byId<HTMLElement>("cfg-userdata-value");
    if (userDataRow) {
      userDataRow.classList.toggle("opacity-50", automatic);
      userDataRow.classList.toggle("pointer-events-none", automatic);
    }
    if (userData) userData.disabled = automatic;
    if (!label) return;
    if (automatic) {
      label.textContent = t("config.storageAutoValue");
    } else if (userData) {
      const mb = Number(userData.value);
      label.textContent = t("config.userDataValue", {
        gb: Math.round((mb / 1024) * 10) / 10,
      });
    }
  };
  autoStorage?.addEventListener("change", syncUserData);
  userData?.addEventListener("input", syncUserData);
  syncUserData();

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
      adbEnabled: byId<HTMLInputElement>("cfg-adb-enabled")?.checked ?? true,
      adbPort: num("cfg-adb", cfg.adbPort),
      storage: {
        // `0` is the automatic sentinel the backend understands.
        userDataMb: autoStorage?.checked
          ? 0
          : Math.max(6144, Math.min(65536, Number(userData?.value ?? 6144))),
        cacheMb: cfg.storage.cacheMb,
      },
    };

    try {
      await api.saveConfig(next);
      await loadInfo();
      state.configOpen = false;
      toast(t("config.saved"), "success");
    } catch (error) {
      toast(errorText(error), "error");
    }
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

  const scroller = root.querySelector<HTMLElement>(".page-scroll");
  if (scroller && previousScroll > 0) scroller.scrollTop = previousScroll;

  root.querySelectorAll<HTMLElement>("[data-tab]").forEach((element) => {
    element.addEventListener("click", () => {
      const tab = element.dataset.tab as Tab | undefined;
      if (!tab || tab === state.tab) return;
      state.tab = tab;
      state.configOpen = false;
      renderShell();
    });
  });

  switch (state.tab) {
    case "home":
      attachDevices();
      attachEmbed();
      attachVirtualization();
      attachSettingsPage();
      attachLogPanel();
      attachUpdate();
      attachSettings();
      break;
    case "instances":
      attachInstances();
      attachVirtualization();
      attachLogPanel();
      attachUpdate();
      break;
    case "plugins":
      attachPlugins();
      attachLogPanel();
      attachUpdate();
      attachSettings();
      break;
  }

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

function attachUpdate(): void {
  on("btn-open-release", "click", async () => {
    const url = state.update?.releaseUrl;
    if (!url) return;
    try {
      await api.openUrl(url);
    } catch (error) {
      toast(errorText(error), "error");
    }
  });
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

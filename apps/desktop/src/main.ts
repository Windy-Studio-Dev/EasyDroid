// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 EasyDroid contributors

import "./styles.css";
import "./design.css";
import deviceScreen from "./assets/device-screen.png";
import appIconUrl from "../src-tauri/icons/128x128@2x.png";
import { confirm, open } from "@tauri-apps/plugin-dialog";
import { listen } from "@tauri-apps/api/event";
import { api, errorText, isTauri } from "./api";
import { icon, type IconName } from "./icons";
import { t, setLocale, type MessageKey } from "./i18n";
import { uiButton, uiSegments, uiSelect, uiSelectOptions, uiTextInput } from "./ui-kit";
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
import { installPreviewMock, isPreview, previewParam } from "./preview";
import { MEMORY_LIMITS, STORAGE_LIMITS, formatGib } from "./limits";

// `?preview=1` in a plain browser: install the in-memory backend before any
// component calls IPC. No-op inside Tauri and in normal browser visits.
if (isPreview()) installPreviewMock();

type Tab = "home" | "instances" | "plugins";
type SettingsTab = "performance" | "display" | "storage" | "appearance";

const app = document.querySelector<HTMLDivElement>("#app");
if (!app) throw new Error("missing #app root element");
const root = app;

const prefs = loadPrefs();
const devicePrefs = loadDevicePrefs();
setLocale(prefs.locale);
applyTheme(prefs.theme);
prefs.style = "material";
applyStyle("material");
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
  memoryLimits: null as import("./types").MemoryLimits | null,
  storageInfo: null as import("./types").StorageInfo | null,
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
  booting: false,
  bootDone: false,
  bootPct: 5,
  bootStage: "vm",
  instances: [] as import("./types").InstanceInfo[],
  currentInstance: "default",
};

// Preview deep links, e.g. /?preview=1&tab=home&settings=display&theme=dark
if (isPreview()) {
  const pvTab = previewParam("tab");
  if (pvTab === "instances" || pvTab === "plugins") state.tab = pvTab;
  const pvSettings = previewParam("settings");
  if (
    pvSettings === "performance" ||
    pvSettings === "display" ||
    pvSettings === "storage" ||
    pvSettings === "appearance" ||
    pvSettings === "other"
  ) {
    state.settingsTab = pvSettings === "other" ? "appearance" : pvSettings;
    state.configOpen = true;
  }
  if (previewParam("about") === "1") state.aboutOpen = true;
  if (previewParam("log") === "1") state.logOpen = true;
  const pvTheme = previewParam("theme");
  if (pvTheme === "light" || pvTheme === "dark") applyTheme(pvTheme);
  const pvStyle = previewParam("style");
  if (pvStyle === "material" || pvStyle === "fluent" || pvStyle === "liquid") applyStyle(pvStyle);
  const pvLocale = previewParam("locale");
  if (pvLocale === "en" || pvLocale === "zh") setLocale(pvLocale);
}

/* ------------------------------- Helpers ------------------------------- */

function byId<T extends HTMLElement>(id: string): T | null {
  return root.querySelector<T>(`#${id}`);
}

function on(id: string, type: string, handler: (event: Event) => void): void {
  byId(id)?.addEventListener(type, handler);
}


function topNavItem(id: Tab, label: string): string {
  const active = state.tab === id;
  return `<button type="button" class="ed-topnav__link ${active ? "is-active" : ""}" data-tab="${id}" aria-current="${active ? "page" : "false"}">${esc(label)}</button>`;
}

/**
 * Shell + page. A 64px Material 3 top app bar (brand · text nav · icon actions)
 * over a centered 1120px container — the same m3-* rules as windybbs.dpdns.org.
 * Key mapping and the log panel live on the emulator window, not in this nav.
 */
function shell(page: string): string {
  const dark = document.documentElement.dataset.theme === "dark";
  return `
  <div class="ed-window">
    <header class="ed-topbar">
      <div class="ed-container ed-topbar__in">
        <div class="ed-brand" title="EasyDroid">
          <img class="ed-brand__icon" src="${appIconUrl}" alt="" width="32" height="32" />
          <span class="ed-brand__name">Easy<strong>Droid</strong></span>
        </div>
        <nav class="ed-topnav" aria-label="EasyDroid">
          ${topNavItem("home", t("nav.devices"))}
          ${topNavItem("instances", t("nav.instances"))}
          ${topNavItem("plugins", t("nav.plugins"))}
        </nav>
        <div class="ed-topbar__actions">
          ${uiButton({ id: "btn-sidebar-log", icon: "terminal", iconOnly: true, variant: "subtle", title: t("nav.log") })}
          ${uiButton({ id: "btn-sidebar-settings", icon: "settings", iconOnly: true, variant: "subtle", title: t("nav.settings") })}
          ${uiButton({ id: "btn-sidebar-about", icon: "info", iconOnly: true, variant: "subtle", title: t("about.title") })}
          ${uiButton({ id: "btn-quick-theme", icon: dark ? "sun" : "moon", iconOnly: true, variant: "subtle", title: t("settings.theme") })}
        </div>
      </div>
    </header>
    <main class="ed-main page-scroll">
      <div class="ed-container ed-page">
        ${state.bootError ? `<div class="ed-banner ed-banner--warn">${icon("alert-triangle", 16)}<span>${esc(state.bootError)}</span></div>` : ""}
        ${page}
      </div>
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
 * or a single button that fixes it, instead of a WHPX × buried in a status
 * line. The banner stays invisible while the probe is still running, so a slow
 * PowerShell round-trip does not make the page flash.
 */
function virtualizationBanner(): string {
  const v = state.virtualization;
  if (!v || v.ready) return "";
  if (v.rebootRequired) {
    return `
  <div class="ed-banner ed-banner--warn">
    ${icon("alert-triangle", 17)}
    <div class="ed-banner__body">
      <div class="ed-banner__title">${esc(t("virt.rebootTitle"))}</div>
      <div>${esc(t("virt.rebootHint"))}</div>
    </div>
    ${uiButton({ id: "btn-reboot", label: t("virt.reboot"), variant: "primary", className: "ed-btn--sm" })}
  </div>`;
  }
  const items = v.problems
    .map((p) => `<li>${esc(describeVirtualizationProblem(p))}</li>`)
    .join("");
  const canFix = !v.cpuVirtualization ? false : true;
  return `
  <div class="ed-banner ed-banner--warn">
    ${icon("alert-triangle", 17)}
    <div class="ed-banner__body">
      <div class="ed-banner__title">${esc(t("virt.notReady"))}</div>
      <ul class="ed-banner__list">${items}</ul>
      ${canFix ? "" : `<div>${esc(t("virt.biosHint"))}</div>`}
    </div>
    ${canFix ? uiButton({ id: "btn-fix-virt", label: t("virt.fix"), variant: "primary", className: "ed-btn--sm" }) : ""}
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

type ManagerInstance = { id: string; label: string; running: boolean; active?: boolean };

/**
 * One device card: a real Android desktop screenshot in a simple screen frame
 * plus the concrete facts (Android 12, CPU, RAM, resolution, storage) and one
 * primary action. Solid md-outlined-card — no glass, no abstract logo phone.
 */
function deviceHero(inst: ManagerInstance): string {
  const cfg = state.info!.config;
  const isDefault = inst.id === "default";
  const running = inst.running;
  const name = deviceName(inst.id, inst.label);
  const res = `${cfg.resolution.width}×${cfg.resolution.height}`;
  const userDataMb = cfg.storage?.userDataMb ?? 0;
  const storage = formatGib(userDataMb > 0 ? userDataMb : STORAGE_LIMITS.userDataFallback);
  const power = running
    ? uiButton({
        id: isDefault ? "btn-stop" : undefined,
        attrs: isDefault ? undefined : `data-card-stop="${esc(inst.id)}"`,
        icon: "stop",
        iconSize: 15,
        label: t("devices.stop"),
        variant: "outline",
        className: "ed-btn--lg ed-power-btn is-running",
      })
    : uiButton({
        id: isDefault ? "btn-start" : undefined,
        attrs: isDefault ? undefined : `data-card-start="${esc(inst.id)}" data-card-label="${esc(inst.label)}"`,
        icon: "play",
        iconSize: 15,
        label: state.busy && isDefault ? t("devices.starting") : t("devices.start"),
        variant: "primary",
        className: "ed-btn--lg ed-power-btn",
        disabled: state.busy && isDefault,
      });
  return `
  <md-outlined-card class="ed-hero ${running ? "is-running" : ""}" data-device-name="${esc(name.toLowerCase())}" data-device-id="${esc(inst.id)}">
    <div class="ed-hero__grid">
      <div class="ed-device">
        <img class="ed-device__screen" src="${deviceScreen}" alt="${esc(name)} Android 12 桌面" draggable="false" />
      </div>
      <div class="ed-hero__content">
        <div class="ed-hero__head">
          <div class="ed-hero__ident">
            <h2 class="ed-hero__name">${esc(name)}</h2>
            <div class="ed-chiprow">
              <span class="ed-status ${running ? "is-running" : ""}"><i></i>${running ? esc(t("mgr.running")) : esc(t("mgr.stopped"))}</span>
              <span class="ed-chip ed-chip--os">Android ${esc(String(cfg.androidApi === 31 ? "12" : (cfg.androidApi ?? 31)))}</span>
              <span class="ed-chip">${cfg.cpuCores} ${esc(t("settings.cores"))}</span>
              <span class="ed-chip">${formatGib(cfg.ramMb)}</span>
              <span class="ed-chip">${res}<span class="ed-dotsep"> · </span>${cfg.resolution.dpi ?? 320} DPI</span>
              <span class="ed-chip">${storage}</span>
            </div>
          </div>
          <div class="ed-hero__power">
            ${running && state.startedAt && isDefault ? `<span class="ed-uptime">${icon("activity", 13)}<span id="uptime-timer">${uptime()}</span></span>` : ""}
            ${power}
          </div>
        </div>
      </div>
    </div>
  </md-outlined-card>`;
}

/** One instance row for the multi-instance page. */
function instanceTile(inst: ManagerInstance, big = false): string {
  const running = inst.running;
  const active = inst.id === state.currentInstance;
  const name = deviceName(inst.id, inst.label);
  const isDefault = inst.id === "default";
  const actions: string[] = [];
  if (!active) {
    actions.push(
      uiButton({
        attrs: `data-instance-switch="${esc(inst.id)}"`,
        label: t("instances.setCurrent"),
        variant: "tonal",
        className: "ed-btn--sm",
      }),
    );
  }
  if (!isDefault) {
    actions.push(
      running
        ? uiButton({
            attrs: `data-card-stop="${esc(inst.id)}"`,
            icon: "stop",
            iconSize: 13,
            label: t("instances.stop"),
            variant: "outline",
            className: "ed-btn--sm",
          })
        : uiButton({
            attrs: `data-card-start="${esc(inst.id)}" data-card-label="${esc(inst.label)}"`,
            icon: "play",
            iconSize: 13,
            label: t("instances.start"),
            variant: "primary",
            className: "ed-btn--sm",
          }),
    );
  }
  return `
  <md-outlined-card class="ed-instance ${active ? "is-current" : ""} ${running ? "is-running" : ""} ${big ? "ed-instance--lg" : ""}" data-device-name="${esc(name.toLowerCase())}" data-device-id="${esc(inst.id)}">
    <div class="ed-instance__inner">
      <span class="ed-instance__thumb"><img src="${deviceScreen}" alt="" draggable="false" /></span>
      <div class="ed-instance__body">
        <div class="ed-instance__title">
          <h3>${esc(name)}</h3>
          ${active ? `<span class="ed-tag">${esc(t("instances.active"))}</span>` : ""}
        </div>
        <p class="ed-instance__meta">${esc(inst.id === "default" ? "default" : inst.id)} · ${esc(running ? t("instances.running") : t("instances.stopped"))}</p>
        <div class="ed-instance__foot">
          <span class="ed-status ed-status--sm ${running ? "is-running" : ""}"><i></i>${running ? esc(t("instances.running")) : esc(t("instances.stopped"))}</span>
          <span class="ed-instance__actions">${actions.join("")}</span>
        </div>
      </div>
    </div>
  </md-outlined-card>`;
}

function devicesPage(): string {
  const list = managerInstances();
  const current = list.find((item) => item.id === state.currentInstance) ?? list[0];
  return `
  ${state.logOpen ? logPanel() : ""}
  <header class="ed-pagehead">
    <div class="ed-pagehead__text">
      <h1 class="ed-title">${esc(t("devices.title"))}</h1>
      <p class="ed-subtitle">${esc(t("home.devicesSub", { n: list.length }))}</p>
    </div>
    <div class="ed-pagehead__actions">
      ${uiButton({ id: "btn-configure", icon: "sliders", label: t("mgr.settings"), variant: "outline", className: "ed-pagehead__btn" })}
      ${uiButton({ id: "btn-add", icon: "plus", label: t("mgr.create"), variant: "primary", className: "ed-pagehead__btn" })}
    </div>
  </header>
  ${state.virtualization && !state.virtualization.ready ? virtualizationBanner() : ""}
  ${deviceHero(current)}`;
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
    <header id="emulator-toolbar" class="emulator-toolbar ed-emulator-toolbar">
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
        ${uiButton({ id: "btn-emulator-keymap", icon: "keymap", iconSize: 14, label: t("nav.keymap"), variant: "subtle", className: "emulator-action-btn" })}
        ${uiButton({ id: "btn-emulator-new", icon: "plus", iconSize: 14, label: t("emulator.newInstance"), variant: "subtle", className: "emulator-action-btn" })}
        ${uiButton({ id: "btn-emulator-stop-instance", label: t("emulator.stopInstance"), variant: "subtle", className: "emulator-action-btn" })}
        ${uiButton({ id: "btn-emulator-fit", icon: "monitor", iconSize: 14, label: t("emulator.fit"), variant: "subtle", className: "emulator-action-btn" })}
        ${uiButton({ id: "btn-emulator-detach", icon: "close", iconSize: 14, label: t("emulator.detach"), variant: "subtle", className: "emulator-action-btn" })}
      </div>
    </header>
    <div id="emulator-surface" class="emulator-surface ed-emulator-surface">
      ${
        state.booting && !state.bootDone
          ? bootScreen()
          : `<div class="emulator-placeholder">
        ${icon("monitor", 34)}
        <span>${esc(t("emulator.title"))}</span>
      </div>`
      }
    </div>
  </div>`;
}

/** Stage code (from the boot script) → localised label. */
function bootStageLabel(stage: string): string {
  switch (stage) {
    case "adb":
      return t("boot.stageAdb");
    case "services":
      return t("boot.stageServices");
    case "launcher":
      return t("boot.stageLauncher");
    case "desktop":
      return t("boot.stageDesktop");
    case "done":
      return t("boot.stageDone");
    default:
      return t("boot.stageVm");
  }
}

/** Boot progress screen shown in the emulator surface until Android is up. */
function bootScreen(): string {
  return `
  <div class="ed-boot" id="boot-screen">
    <div class="ed-boot__inner">
      <div class="ed-boot__mark"><img src="${appIconUrl}" alt="" width="56" height="56" /></div>
      <h2 class="ed-boot__title">${esc(t("boot.title"))}</h2>
      <p class="ed-boot__stage" id="boot-stage">${esc(bootStageLabel(state.bootStage))}</p>
      <div class="ed-boot__bar" id="boot-bar" role="progressbar" aria-valuemin="0" aria-valuemax="100" aria-valuenow="${state.bootPct}">
        <i id="boot-fill" style="width:${state.bootPct}%"></i>
      </div>
      <div class="ed-boot__meta"><span id="boot-pct">${state.bootPct}%</span><span>${esc(t("boot.hint"))}</span></div>
    </div>
  </div>`;
}

function instancesPage(): string {
  const list = managerInstances();
  return `
  <header class="ed-pagehead">
    <div class="ed-pagehead__text">
      <h1 class="ed-title">${esc(t("instances.title"))}</h1>
      <p class="ed-subtitle">${esc(t("instances.hint"))}</p>
    </div>
    <div class="ed-pagehead__actions">
      ${uiButton({ id: "instances-new", icon: "plus", label: t("instances.new"), variant: "primary", className: "ed-pagehead__btn" })}
    </div>
  </header>
  <div class="ed-instgrid ed-instgrid--page">${list.map((inst) => instanceTile(inst, true)).join("")}</div>`;
}

function dashboardStepper(
  name: string,
  value: number,
  min: number,
  max: number,
  step: number,
  unit: string,
  disabled = false,
): string {
  // Layout glue only: two official md-icon-buttons around an official
  // md-outlined-text-field. Values are still persisted by commitStepper().
  return `
    <span class="ui-stepper ${disabled ? "is-disabled" : ""}">
      <md-icon-button data-stepper="${esc(name)}" data-delta="${-step}" aria-label="${esc(name)} −${step}" ${disabled ? "disabled" : ""}><span class="ui-ico" aria-hidden="true">${icon("minus", 18)}</span></md-icon-button>
      <md-outlined-text-field class="ui-stepper__field" data-stepper-input="${esc(name)}" type="number" min="${min}" max="${max}" step="${step}" value="${value}" label="${esc(unit)}" ${disabled ? "disabled" : ""}></md-outlined-text-field>
      <md-icon-button data-stepper="${esc(name)}" data-delta="${step}" aria-label="${esc(name)} +${step}" ${disabled ? "disabled" : ""}><span class="ui-ico" aria-hidden="true">${icon("plus", 18)}</span></md-icon-button>
    </span>`;
}

/** One-click values under a stepper (the stepper stays the source of truth). */
function stepPresets(
  name: string,
  values: readonly number[],
  current: number,
  label: (value: number) => string,
  active = true,
): string {
  const items = values
    .map(
      (value) =>
        `<md-filter-chip label="${esc(label(value))}" data-step-preset="${esc(name)}" data-preset-value="${value}" ${active && value === current ? "selected" : ""}></md-filter-chip>`,
    )
    .join("");
  return `<md-chip-set class="ui-chips">${items}</md-chip-set>`;
}

/**
 * Settings are grouped like Material 3 "settings cards": each group is one
 * rounded card, rows are title + supporting text + trailing control (MuMu's
 * clearest idea, minus the chrome).
 */
const SETTINGS_TABS: Array<{ id: SettingsTab; icon: IconName; key: MessageKey }> = [
  { id: "performance", icon: "sliders", key: "settings.tabPerf" },
  { id: "display", icon: "monitor", key: "settings.tabDisplay" },
  { id: "storage", icon: "hard-drive", key: "settings.secStorage" },
  { id: "appearance", icon: "palette", key: "settings.secAppearance" },
];

/** One-line summary of the current userdata filesystem vs. the configured size. */
function storageSummary(): string {
  const info = state.storageInfo;
  if (!info || info.filesystemMb == null) return "";
  const cur = formatGib(info.filesystemMb);
  if (info.willGrow) {
    return t("settings.storageWillGrow", { from: cur, to: formatGib(info.requestedMb) });
  }
  if (info.shrinkIgnored) return t("settings.storageNoShrink", { cur });
  return t("settings.storageCurrent", { cur });
}

async function refreshStorageInfo(): Promise<void> {
  try {
    state.storageInfo = await api.storageInfo();
    if (state.configOpen) renderShell();
  } catch {
    // Older backend has no storage_info; the hint simply stays hidden.
  }
}

function settingsGroup(title: string, rows: string, hint = ""): string {
  return `<section class="ed-group">
      <header class="ed-group__head"><h3>${esc(title)}</h3>${hint ? `<span>${esc(hint)}</span>` : ""}</header>
      <md-outlined-card class="ed-group__card">${rows}</md-outlined-card>
    </section>`;
}

function settingRow(iconName: IconName, title: string, desc: string, control: string): string {
  return `
  <div class="ed-row">
    <span class="ed-row__icon">${icon(iconName, 17)}</span>
    <div class="ed-row__text">
      <div class="ed-row__title">${esc(title)}</div>
      ${desc ? `<div class="ed-row__desc">${esc(desc)}</div>` : ""}
    </div>
    <div class="ed-row__control">${control}</div>
  </div>`;
}

function selectControl(
  key: string,
  value: string,
  options: Array<[string, string]>,
  label = "",
): string {
  return uiSelect({ attrs: `data-device-select="${esc(key)}"`, value, options, label });
}

function clampValue(value: number, min: number, max: number): number {
  return Math.min(max, Math.max(min, value));
}

/**
 * Pixel bounds for the custom display-size fields. Keep in sync with
 * RESOLUTION_MIN_* / RESOLUTION_MAX_* in crates/easydroid-core/src/config.rs
 * (the backend validates and clamps to the same numbers).
 */
const RESOLUTION_LIMITS = {
  width: { min: 320, max: 3840 },
  height: { min: 320, max: 2160 },
} as const;

type ResolutionAxis = keyof typeof RESOLUTION_LIMITS;

/**
 * The four classic quick-pick modes. They stay in a segmented control, which
 * Material renders as a single-row grid (it cannot wrap); larger modes are
 * offered as wrapping chips below instead of squeezing seven labels together.
 */
const RESOLUTION_PRESETS = [
  { value: "1024x576", label: "1024×576" },
  { value: "1280x720", label: "1280×720" },
  { value: "1600x900", label: "1600×900" },
  { value: "1920x1080", label: "1920×1080" },
];

/** Additional quick modes, rendered as filter chips under the segmented row. */
const RESOLUTION_EXTRA_PRESETS = [
  { value: "1366x768", label: "1366×768" },
  { value: "1440x900", label: "1440×900" },
  { value: "2560x1440", label: "2560×1440" },
];

// Layout glue for the custom-resolution block. Scoped to its own classes so
// the few settings-only rules can live with the control itself.
const RESOLUTION_STYLES = `<style>
  .ed-resolutionctl { display: flex; flex-direction: column; align-items: flex-end; gap: 8px; max-width: 100%; }
  .ed-resolutionctl .ui-stepper md-outlined-text-field { width: 100px; }
  .ed-resolutionctl__custom { display: flex; flex-wrap: wrap; align-items: center; justify-content: flex-end; gap: 6px; }
  .ed-resolutionctl__times { color: var(--ed-ink-2); font-size: 14px; line-height: 1; }
  .ed-resolutionctl__actions { display: flex; flex-wrap: wrap; align-items: center; justify-content: flex-end; gap: 8px; }
  .ed-resolutionctl__actions .ed-rangehint { max-width: 330px; text-align: right; }
</style>`;

/**
 * Parse one custom width/height: a plain non-negative number, rounded to a
 * whole (even) pixel count and rejected when outside the backend's bounds.
 */
function parseResolutionDimension(axis: ResolutionAxis, raw: string | number): number | null {
  const text = String(raw).trim();
  if (!/^\d+(?:\.\d+)?$/.test(text)) return null;
  const { min, max } = RESOLUTION_LIMITS[axis];
  const rounded = Math.round(Number(text));
  if (!Number.isFinite(rounded) || rounded < min || rounded > max) return null;
  // Even dimensions are the safest for the guest display and touch range.
  return clampValue(Math.round(rounded / 2) * 2, min, max);
}

/**
 * Custom width/height stepper. Its buttons save the pair immediately (like
 * dashboardStepper); the Apply button is for directly typed values.
 */
function resolutionStepper(axis: ResolutionAxis, value: number): string {
  const { min, max } = RESOLUTION_LIMITS[axis];
  const label = t(axis === "width" ? "settings.resolutionWidth" : "settings.resolutionHeight");
  return `
    <span class="ui-stepper">
      <md-icon-button data-resolution-step="${axis}" data-delta="-2" aria-label="${esc(label)} −2"><span class="ui-ico" aria-hidden="true">${icon("minus", 18)}</span></md-icon-button>
      <md-outlined-text-field class="ui-stepper__field" data-resolution-input="${axis}" type="number" min="${min}" max="${max}" step="2" value="${value}" label="${esc(label)}"></md-outlined-text-field>
      <md-icon-button data-resolution-step="${axis}" data-delta="2" aria-label="${esc(label)} +2"><span class="ui-ico" aria-hidden="true">${icon("plus", 18)}</span></md-icon-button>
    </span>`;
}

/** Presets plus custom width/height for the Display settings tab. */
function resolutionControl(width: number, height: number): string {
  const w = RESOLUTION_LIMITS.width;
  const h = RESOLUTION_LIMITS.height;
  const current = `${width}x${height}`;
  const moreChips = RESOLUTION_EXTRA_PRESETS.map(
    (preset) =>
      `<md-filter-chip label="${esc(preset.label)}" data-segmented="resolution" data-value="${esc(preset.value)}" ${preset.value === current ? "selected" : ""}></md-filter-chip>`,
  ).join("");
  return `${RESOLUTION_STYLES}
    <div class="ed-resolutionctl">
      ${uiSegments("resolution", RESOLUTION_PRESETS, current)}
      <md-chip-set class="ui-chips" aria-label="${esc(t("settings.resolutionMorePresets"))}">${moreChips}</md-chip-set>
      <div class="ed-resolutionctl__custom">
        ${resolutionStepper("width", width)}
        <span class="ed-resolutionctl__times" aria-hidden="true">×</span>
        ${resolutionStepper("height", height)}
      </div>
      <div class="ed-resolutionctl__actions">
        <span class="ed-rangehint">${esc(t("settings.resolutionRangeHint", { minW: w.min, maxW: w.max, minH: h.min, maxH: h.max }))}</span>
        ${uiButton({ id: "resolution-apply", attrs: "data-resolution-apply", label: t("settings.resolutionApply"), variant: "tonal", className: "ed-btn--sm" })}
      </div>
    </div>`;
}

function settingsTabContent(tab: SettingsTab): string {
  const cfg = state.info!.config;
  const dp = devicePrefs;
  const hardware = cfg.renderer === "software" ? "software" : "vulkan";
  if (tab === "performance") {
    const cores = cfg.cpuCores ?? 4;
    // Host-aware range from the backend (75% of physical RAM, presets
    // filtered); falls back to the static limits.ts constants until it loads.
    const memMin = state.memoryLimits?.minMb ?? MEMORY_LIMITS.min;
    const memMax = state.memoryLimits?.maxMb ?? MEMORY_LIMITS.max;
    const memStep = state.memoryLimits?.stepMb ?? MEMORY_LIMITS.step;
    const memPresets = state.memoryLimits?.presetsMb ?? MEMORY_LIMITS.presets;
    const mem = clampValue(cfg.ramMb ?? MEMORY_LIMITS.fallback, memMin, memMax);
    return `
      ${settingsGroup(
        t("settings.groupGraphics"),
        settingRow(
          "monitor",
          t("settings.gpuRenderer"),
          t("settings.gpuRendererHint"),
          uiSegments(
            "renderer",
            [
              { value: "vulkan", label: "Vulkan" },
              { value: "software", label: t("renderer.software") },
            ],
            hardware,
          ),
        ) +
          settingRow(
            "zap",
            t("config.accel"),
            t("settings.accelHint"),
            uiSegments(
              "accel",
              [
                { value: "whpx", label: "WHPX" },
                { value: "tcg", label: "TCG" },
              ],
              cfg.accel ?? "whpx",
            ),
          ),
      )}
      ${settingsGroup(
        t("settings.groupCompute"),
        settingRow(
          "cpu",
          t("config.cores"),
          t("settings.cpuCoresHint"),
          dashboardStepper("cpu_cores", cores, 1, Math.max(8, navigator.hardwareConcurrency), 1, t("settings.cores")),
        ) +
          settingRow(
            "layers",
            t("config.ram"),
            t("settings.memoryHint"),
            `<div class="ed-controlstack">
              ${dashboardStepper("memory_mb", mem, memMin, memMax, memStep, "MB")}
              ${stepPresets("memory_mb", memPresets, mem, (v) => `${v / 1024} GB`)}
              <span class="ed-rangehint">${esc(t("settings.rangeHint", { min: memMin, max: memMax, step: memStep, unit: "MiB" }))}</span>
            </div>`,
          ),
        t("settings.applyNote"),
      )}`;
  }
  if (tab === "display") {
    return `
      ${settingsGroup(
        t("settings.groupScreen"),
        settingRow(
          "monitor",
          t("settings.resolution"),
          t("settings.resolutionHint"),
          resolutionControl(cfg.resolution.width, cfg.resolution.height),
        ) +
          settingRow(
            "sliders",
            t("settings.density"),
            t("settings.densityHint"),
            dashboardStepper("density", cfg.resolution.dpi ?? 320, 120, 640, 20, "dpi"),
          ),
        t("settings.applyNote"),
      )}
      ${settingsGroup(
        t("settings.adbGroup"),
        settingRow(
          "terminal",
          t("config.adbEnabled"),
          t("config.adbEnabledHint"),
          uiSegments(
            "adb_enabled",
            [
              { value: "on", label: t("settings.toggleOn") },
              { value: "off", label: t("settings.toggleOff") },
            ],
            cfg.adbEnabled ? "on" : "off",
          ),
        ) +
          settingRow(
            "sliders",
            t("config.adbPort"),
            t("settings.adbHint"),
            dashboardStepper("adb_port", cfg.adbPort ?? 5555, 5555, 5655, 1, "port"),
          ),
        t("settings.applyNote"),
      )}`;
  }
  if (tab === "storage") {
    const rawUserData = cfg.storage?.userDataMb ?? 0;
    const auto = rawUserData <= 0;
    const userData = auto
      ? STORAGE_LIMITS.userDataMin
      : clampValue(rawUserData, STORAGE_LIMITS.userDataMin, STORAGE_LIMITS.userDataMax);
    const cache = clampValue(cfg.storage?.cacheMb ?? STORAGE_LIMITS.cacheFallback, STORAGE_LIMITS.cacheMin, STORAGE_LIMITS.cacheMax);
    const loc = state.dataLocation;
    const path = loc?.root ?? state.info!.dirs.root;
    const free =
      loc?.freeMb != null
        ? t("settings.freeSpace", { gb: Math.round((loc.freeMb / 1024) * 10) / 10 })
        : "";
    return `
      ${settingsGroup(
        t("settings.groupPartitions"),
        settingRow(
          "hard-drive",
          t("settings.userData"),
          t("settings.userDataHint"),
          `<div class="ed-controlstack">
            ${uiSegments("userdata_mode", [
              { value: "auto", label: t("settings.modeAuto") },
              { value: "custom", label: t("settings.modeCustom") },
            ], auto ? "auto" : "custom")}
            ${dashboardStepper("userdata_mb", userData, STORAGE_LIMITS.userDataMin, STORAGE_LIMITS.userDataMax, STORAGE_LIMITS.userDataStep, "MB", auto)}
            ${stepPresets("userdata_mb", STORAGE_LIMITS.userDataPresets, userData, (v) => `${v / 1024} GB`, !auto)}
            <span class="ed-rangehint">${esc(auto ? t("settings.userDataAutoHint") : t("settings.rangeHint", { min: STORAGE_LIMITS.userDataMin, max: STORAGE_LIMITS.userDataMax, step: STORAGE_LIMITS.userDataStep, unit: "MiB" }))}</span>
            ${storageSummary() ? `<span class="ed-rangehint ed-storage-summary">${esc(storageSummary())}</span>` : ""}
          </div>`,
        ) +
          settingRow(
            "folder",
            t("settings.cachePart"),
            t("settings.cachePartHint"),
            dashboardStepper("cache_mb", cache, STORAGE_LIMITS.cacheMin, STORAGE_LIMITS.cacheMax, STORAGE_LIMITS.cacheStep, "MB"),
          ),
        t("settings.applyNote"),
      )}
      ${settingsGroup(
        t("settings.groupDataDir"),
        `<div class="ed-datapath">
          <span class="ed-row__icon">${icon("folder", 17)}</span>
          <div class="ed-datapath__text">
            <span class="ed-row__title">${esc(t("settings.dataDir"))}</span>
            <code title="${esc(path)}">${esc(path)}</code>
            ${free ? `<span class="ed-row__desc">${esc(free)}</span>` : ""}
          </div>
        </div>
        <div class="ed-diractions">
          ${uiButton({ id: "btn-open-data", icon: "folder", iconSize: 14, label: t("settings.openDir"), variant: "outline", className: "ed-btn--sm" })}
          ${uiButton({ id: "btn-move-data", icon: "move", iconSize: 14, label: t("settings.moveData"), variant: "outline", className: "ed-btn--sm" })}
          ${loc?.relocated ? uiButton({ id: "btn-reset-data", icon: "rotate-ccw", iconSize: 14, label: t("settings.resetData"), variant: "subtle", className: "ed-btn--sm" }) : ""}
        </div>`,
        t("settings.dataLocationHint"),
      )}`;
  }
  return `
    ${settingsGroup(
      t("settings.groupLanguage"),
      settingRow(
        "globe",
        t("settings.language"),
        "",
        uiSegments(
          "locale",
          [
            { value: "zh", label: "简体中文" },
            { value: "en", label: "English" },
          ],
          prefs.locale,
        ),
      ) +
        settingRow(
          "globe",
          t("settings.timezone"),
          "",
          selectControl(
            "timezone",
            dp.timezone,
            [
              ["Asia/Shanghai", t("settings.tzChina")],
              ["UTC", t("settings.tzUtc")],
            ],
            t("settings.timezone"),
          ),
        ),
    )}
    ${settingsGroup(
      t("settings.groupAppearance"),
      settingRow(
        "sun",
        t("settings.theme"),
        "",
        uiSegments(
          "theme",
          [
            { value: "system", label: t("settings.themeSystem") },
            { value: "dark", label: t("settings.themeDark") },
            { value: "light", label: t("settings.themeLight") },
          ],
          prefs.theme,
        ),
      ),
    )}`;
}

function configModal(): string {
  const active = SETTINGS_TABS.find((tab) => tab.id === state.settingsTab) ?? SETTINGS_TABS[0];
  const subtitles: Record<SettingsTab, string> = {
    performance: t("settings.panePerformanceSub"),
    display: t("settings.paneDisplaySub"),
    storage: t("settings.paneStorageSub"),
    appearance: t("settings.paneAppearanceSub"),
  };
  const tabs = SETTINGS_TABS.map(
    (tab) =>
      `<button type="button" class="ed-snav__item ${tab.id === active.id ? "is-active" : ""}" data-settings-tab="${esc(tab.id)}" aria-current="${tab.id === active.id ? "page" : "false"}">
        <span class="ed-snav__ico">${icon(tab.icon, 17)}</span>
        <span class="ed-snav__label">${esc(t(tab.key))}</span>
        ${tab.id === active.id ? `<span class="ed-snav__dot"></span>` : ""}
      </button>`,
  ).join("");
  return `
  <div class="ed-scrim" id="modal-backdrop">
    <div class="ed-dialog ed-dialog--settings" role="dialog" aria-modal="true" aria-label="${esc(t("mgr.settingsTitle"))}">
      <aside class="ed-snav">
        <nav class="ed-snav__list" aria-label="${esc(t("settings.title"))}">${tabs}</nav>
        <div class="ed-snav__foot">${icon("shield", 15)}<span>${esc(t("settings.summaryShort"))}</span></div>
      </aside>
      <section class="ed-sbody">
        <header class="ed-sbody__head">
          <div>
            <h2 class="ed-dialog__title">${esc(t(active.key))}</h2>
            <p class="ed-dialog__subtitle">${esc(subtitles[active.id])}</p>
          </div>
          ${uiButton({ id: "cfg-close", icon: "close", iconOnly: true, variant: "subtle", title: t("common.close"), className: "ed-dialog__close" })}
        </header>
        <div class="ed-sbody__scroll">${settingsTabContent(active.id)}</div>
      </section>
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
        : `${state.info?.os ?? "windows"} · ${state.info?.arch ?? "x86_64"}`;
  return `
  <div class="ed-scrim" id="about-backdrop">
    <div class="ed-dialog ed-dialog--about" role="dialog" aria-modal="true" aria-label="${esc(t("about.title"))}">
      ${uiButton({ id: "about-close", icon: "close", iconOnly: true, variant: "subtle", title: t("common.close"), className: "ed-dialog__close ed-dialog__close--float" })}
      <div class="ed-about__hero">
        <img class="ed-about__logo" src="${appIconUrl}" alt="EasyDroid" width="104" height="104" />
        <h2 class="ed-about__name">Easy<strong>Droid</strong></h2>
        <p class="ed-about__tagline">${esc(t("about.tagline"))}</p>
        <div class="ed-about__chips">
          <span class="ed-chip">${esc(t("about.version"))} ${esc(state.info?.appVersion ?? "")}</span>
          <span class="ed-chip">Tauri 2</span>
          <span class="ed-chip">crosvm</span>
          <span class="ed-chip">GPL-3.0</span>
        </div>
      </div>
      <div class="ed-about__update">${icon("sparkles", 15)}<span>${esc(updateText)}</span></div>
      <div class="ed-about__actions">
        ${uiButton({
          id: "about-check-update",
          icon: "refresh",
          iconSize: 14,
          label: state.aboutChecking ? t("about.checking") : t("about.checkUpdate"),
          variant: "primary",
          className: "about-action-btn",
          disabled: state.aboutChecking,
        })}
        ${u?.available ? uiButton({ id: "btn-open-release", label: t("update.download"), variant: "tonal", className: "about-action-btn" }) : ""}
      </div>
      <div class="ed-about__links">
        ${uiButton({ attrs: 'data-about-link="website"', icon: "globe", iconSize: 14, label: t("about.website"), variant: "subtle", className: "about-link-btn" })}
        ${uiButton({ attrs: 'data-about-link="repo"', icon: "external-link", iconSize: 14, label: t("about.repo"), variant: "subtle", className: "about-link-btn" })}
        ${uiButton({ attrs: 'data-about-link="issue"', icon: "info", iconSize: 14, label: t("about.issue"), variant: "subtle", className: "about-link-btn" })}
        ${uiButton({ id: "about-plugins", icon: "plugins", iconSize: 14, label: t("about.plugins"), variant: "subtle", className: "about-link-btn" })}
      </div>
      <footer class="ed-about__foot">${esc(t("about.studio"))}<span class="ed-dotsep">·</span>${esc(t("about.studioSlogan"))}</footer>
    </div>
  </div>`;
}

function renameModal(): string {
  const target = state.renameTarget!;
  return `
  <div class="ed-scrim" id="rename-backdrop">
    <form class="ed-dialog ed-dialog--rename" id="rename-form">
      <div class="ed-rename__head">
        <span class="ed-rename__ico">${icon("smartphone", 18)}</span>
        <div><h2 class="ed-dialog__title">${esc(t("mgr.rename"))}</h2><p class="ed-dialog__subtitle">${esc(t("mgr.renamePrompt"))}</p></div>
      </div>
      ${uiTextInput({ attrs: 'id="rename-input" autocomplete="off"', value: target.name })}
      <div class="ed-rename__actions">
        <button type="button" class="ed-btn ed-btn--subtle" id="rename-cancel">${esc(t("config.cancel"))}</button>
        <button type="submit" class="ed-btn ed-btn--primary" id="rename-save">${esc(t("config.save"))}</button>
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
      <md-outlined-card class="ed-plugin ${plugin.enabled ? "" : "is-off"}">
        <div class="ed-plugin__inner">
          <span class="ed-plugin__icon">${icon("plugins", 20)}</span>
          <div class="ed-plugin__body">
            <div class="ed-plugin__head">
              <h3>${esc(plugin.manifest.name)}</h3>
              <span class="ed-chip ed-chip--quiet">v${esc(plugin.manifest.version)}</span>
              ${plugin.enabled ? "" : `<span class="ed-chip ed-chip--quiet">${esc(t("plugins.disabledShort"))}</span>`}
            </div>
            <p class="ed-plugin__desc">${esc(plugin.manifest.description ?? plugin.manifest.id)}</p>
          </div>
          <div class="ed-plugin__actions">
            ${uiButton({ attrs: `data-plugin-toggle="${esc(plugin.manifest.id)}"`, icon: plugin.enabled ? "plugOff" : "plug", iconSize: 14, label: plugin.enabled ? t("plugins.disable") : t("plugins.enable"), variant: plugin.enabled ? "outline" : "tonal", className: "ed-btn--sm" })}
            ${uiButton({ attrs: `data-plugin-remove="${esc(plugin.manifest.id)}"`, icon: "trash", iconSize: 14, label: t("plugins.uninstall"), variant: "outline", className: "ed-btn--sm" })}
          </div>
        </div>
      </md-outlined-card>`,
    )
    .join("");

  const broken = catalog.broken
    .map(
      (entry) => `
      <md-outlined-card class="ed-plugin ed-plugin--broken">
        <div class="ed-plugin__inner">
          <span class="ed-plugin__icon">${icon("alert-triangle", 20)}</span>
          <div class="ed-plugin__body">
            <p class="ed-plugin__path">${esc(entry.dir)}</p>
            <p class="ed-plugin__desc">${esc(entry.error)}</p>
          </div>
        </div>
      </md-outlined-card>`,
    )
    .join("");

  const empty = catalog.plugins.length === 0 && catalog.broken.length === 0;
  return `
  <header class="ed-pagehead">
    <div class="ed-pagehead__text">
      <h1 class="ed-title">${esc(t("plugins.title"))}</h1>
      <p class="ed-subtitle">${esc(t("plugins.subtitle"))}</p>
    </div>
    <div class="ed-pagehead__actions">
      ${uiButton({ id: "btn-install-local", icon: "import", iconSize: 15, label: t("plugins.installFromFolder"), variant: "primary", className: "ed-pagehead__btn" })}
    </div>
  </header>
  ${
    empty
      ? `<div class="ed-emptycard">
           <span class="ed-emptycard__ico">${icon("plugins", 26)}</span>
           <h3>${esc(t("plugins.empty"))}</h3>
           <p>${esc(t("plugins.emptyHint"))}</p>
         </div>`
      : `<div class="ed-plugins">${installed}${broken}</div>`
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
      // Open the dedicated emulator window: it embeds the crosvm display into
      // itself and shows the boot progress screen there until Android is up.
      await api.openEmulatorWindow().catch((error) => toast(errorText(error), "error"));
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
      await api.closeEmulatorWindow().catch(() => undefined);
      state.embedded = false;
      state.booting = false;
      state.bootDone = false;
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
    root.querySelectorAll<HTMLElement>(".ed-instance").forEach((card) => {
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
  on("btn-key-panel", "click", () => void openKeyPanel());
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
  on("btn-sidebar-log", "click", () => {
    // The log panel lives on the device page; jump there and expand it.
    state.tab = "home";
    state.logOpen = true;
    renderShell();
    startLogPolling();
  });
  on("btn-quick-theme", "click", () => {
    const next: Theme =
      document.documentElement.dataset.theme === "dark" ? "light" : "dark";
    applyTheme(next);
    prefs.theme = next;
    savePrefs(prefs);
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
      state.booting = false;
      state.bootDone = false;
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
  primeMaterialSelects();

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
      break;
    case "instances":
      attachInstances();
      attachVirtualization();
      attachLogPanel();
      break;
    case "plugins":
      attachPlugins();
      attachLogPanel();
      break;
  }

  attachSidebar();
  // Data-directory buttons live in the settings dialog, reachable from every tab.
  attachSettings();
  attachSettingsPage();
  if (state.configOpen) attachModal();
  if (state.aboutOpen) attachAbout();
  if (state.renameTarget) attachRename();
  if (state.embedded) attachEmulatorShell();
}

/** Material's outlined select does not pick up a preselected option until asked. */
function primeMaterialSelects(): void {
  root.querySelectorAll<HTMLElement>("md-outlined-select").forEach((el) => {
    const select = el as unknown as { updateValueAndDisplayText?: () => void };
    select.updateValueAndDisplayText?.();
  });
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
        prefs.locale = value as Locale;
        savePrefs(prefs);
        renderShell();
        return;
      }
      if (group === "theme") {
        applyTheme(value as Theme);
        prefs.theme = value as Theme;
        savePrefs(prefs);
        renderShell();
        return;
      }
      if (group === "style") {
        applyStyle(value as StylePref);
        prefs.style = value as StylePref;
        savePrefs(prefs);
        renderShell();
        return;
      }
      if (group === "userdata_mode") {
        const cur = (config.storage as { userDataMb: number; cacheMb: number } | undefined) ?? {
          userDataMb: 0,
          cacheMb: STORAGE_LIMITS.cacheFallback,
        };
        config.storage = {
          ...cur,
          userDataMb:
            value === "auto"
              ? 0
              : Math.max(STORAGE_LIMITS.userDataMin, cur.userDataMb || STORAGE_LIMITS.userDataMin),
        };
      }
      else if (group === "accel") config.accel = value;
      else if (group === "renderer") config.renderer = value;
      else if (group === "resolution") {
        const cur = config.resolution as { width: number; height: number; dpi?: number };
        const [rawWidth, rawHeight] = value.split("x");
        const width = parseResolutionDimension("width", rawWidth);
        const height = parseResolutionDimension("height", rawHeight);
        if (width == null || height == null) return;
        config.resolution = { width, height, dpi: cur.dpi ?? 320 };
      }
      else if (group === "orientation") config.orientation = value;
      else if (group === "vsync") config.vsync = value === "on";
      else if (group === "adb_enabled") config.adbEnabled = value === "on";
      else return;
      try {
        state.info!.config = await api.saveConfig(config as unknown as AppConfig);
        toast(t("config.saved"), "success");
        void refreshStorageInfo();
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
      // md-outlined-text-field has no `.min`/`.max` DOM properties; the
      // attributes live on the host element.
      const min = Number(input.getAttribute("min") || "0");
      const max = Number(input.getAttribute("max") || "999999");
      input.value = String(Math.min(max, Math.max(min, next)));
      void commitStepper(name, Number(input.value));
    });
  });

  root.querySelectorAll<HTMLInputElement>("[data-stepper-input]").forEach((input) => {
    input.addEventListener("change", () => {
      void commitStepper(input.dataset.stepperInput!, Number(input.value));
    });
  });

  // One-click presets under a stepper. Re-render afterwards so highlight
  // states, the auto/manual segment and the disabled state stay in sync.
  root.querySelectorAll<HTMLElement>("[data-step-preset]").forEach((el) => {
    el.addEventListener("click", async () => {
      const name = el.dataset.stepPreset!;
      const value = Number(el.dataset.presetValue ?? "0");
      const input = root.querySelector<HTMLInputElement>(`[data-stepper-input="${name}"]`);
      if (input) input.value = String(value);
      await commitStepper(name, value);
      renderShell();
    });
  });

  // Custom resolution: +/- updates its field and saves straight away; Apply
  // (or Enter) validates both typed fields together so a partial pair is
  // never written.
  root.querySelectorAll<HTMLElement>("[data-resolution-step]").forEach((el) => {
    el.addEventListener("click", () => {
      const axis = el.dataset.resolutionStep as ResolutionAxis;
      const input = root.querySelector<HTMLInputElement>(`[data-resolution-input="${axis}"]`);
      if (!input) return;
      const limits = RESOLUTION_LIMITS[axis];
      const delta = Number(el.dataset.delta ?? "0");
      const base = parseResolutionDimension(axis, input.value) ?? state.info!.config.resolution[axis];
      input.value = String(clampValue(base + delta, limits.min, limits.max));
      // Stepping behaves like the other settings steppers: the new size saves
      // straight away (the Apply button is for directly typed values).
      void applyCustomResolution();
    });
  });

  root.querySelectorAll<HTMLElement>("[data-resolution-apply]").forEach((el) => {
    el.addEventListener("click", () => void applyCustomResolution());
  });

  root.querySelectorAll<HTMLInputElement>("[data-resolution-input]").forEach((input) => {
    input.addEventListener("keydown", (event) => {
      if (event.key !== "Enter") return;
      event.preventDefault();
      void applyCustomResolution();
    });
  });

  // Quick tiles on the dashboard open the matching settings tab.
  root.querySelectorAll<HTMLElement>("[data-open-settings]").forEach((el) => {
    el.addEventListener("click", () => {
      const tab = el.dataset.openSettings as SettingsTab | undefined;
      if (!tab) return;
      state.aboutOpen = false;
      state.settingsTab = tab;
      state.configOpen = true;
      renderShell();
    });
  });
}

/**
 * Validate the custom width/height fields together and persist them with the
 * current DPI. Invalid values are rejected before any config is written.
 */
async function applyCustomResolution(): Promise<void> {
  const widthInput = root.querySelector<HTMLInputElement>('[data-resolution-input="width"]');
  const heightInput = root.querySelector<HTMLInputElement>('[data-resolution-input="height"]');
  if (!widthInput || !heightInput) return;
  const width = parseResolutionDimension("width", widthInput.value);
  const height = parseResolutionDimension("height", heightInput.value);
  if (width == null || height == null) {
    toast(
      t("settings.resolutionInvalid", {
        minW: RESOLUTION_LIMITS.width.min,
        maxW: RESOLUTION_LIMITS.width.max,
        minH: RESOLUTION_LIMITS.height.min,
        maxH: RESOLUTION_LIMITS.height.max,
      }),
      "error",
    );
    return;
  }
  const config = { ...state.info!.config } as Record<string, unknown>;
  const cur = config.resolution as { width: number; height: number; dpi?: number };
  if (cur.width === width && cur.height === height) {
    // Same mode after rounding: just show the normalised values in the fields.
    widthInput.value = String(width);
    heightInput.value = String(height);
    return;
  }
  config.resolution = { width, height, dpi: cur.dpi ?? 320 };
  try {
    state.info!.config = await api.saveConfig(config as unknown as AppConfig);
    toast(t("config.saved"), "success");
  } catch (error) {
    toast(errorText(error), "error");
    return;
  }
  renderShell();
}

/** Persist a stepper change; shared by the buttons and direct input. */
async function commitStepper(name: string, value: number): Promise<void> {
  if (!Number.isFinite(value)) return;
  const config = { ...state.info!.config } as Record<string, unknown>;
  if (name === "cpu_cores") config.cpuCores = value;
  else if (name === "memory_mb")
    config.ramMb = clampValue(
      Math.round(value),
      state.memoryLimits?.minMb ?? MEMORY_LIMITS.min,
      state.memoryLimits?.maxMb ?? MEMORY_LIMITS.max,
    );
  else if (name === "adb_port") config.adbPort = value;
  else if (name === "fps") config.frameRate = value;
  else if (name === "userdata_mb") {
    const cur = (config.storage as { userDataMb: number; cacheMb: number } | undefined) ?? {
      userDataMb: 0,
      cacheMb: STORAGE_LIMITS.cacheFallback,
    };
    config.storage = {
      ...cur,
      userDataMb: clampValue(
        Math.round(value),
        STORAGE_LIMITS.userDataMin,
        STORAGE_LIMITS.userDataMax,
      ),
    };
  } else if (name === "cache_mb") {
    const cur = (config.storage as { userDataMb: number; cacheMb: number } | undefined) ?? {
      userDataMb: 0,
      cacheMb: STORAGE_LIMITS.cacheFallback,
    };
    config.storage = {
      ...cur,
      cacheMb: clampValue(Math.round(value), STORAGE_LIMITS.cacheMin, STORAGE_LIMITS.cacheMax),
    };
  }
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
function attachInstances(refresh = true): void {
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
  if (refresh) void refreshInstanceList();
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
async function embedEmulator(showError: boolean, targetPid?: number, hidden = false): Promise<boolean> {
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
    const result = await api.embedEmulatorWindow(top, pid, hidden);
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
  on("btn-emulator-keymap", "click", () => {
    void openKeyPanel();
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
      state.booting = false;
      state.bootDone = false;
      renderShell();
    }
  });
}

async function refreshInstanceList(): Promise<void> {
  const snapshot = `${state.currentInstance}|${state.instances
    .map((instance) => `${instance.id}:${instance.label}:${instance.running}:${instance.active}`)
    .join("|")}`;
  try {
    state.instances = await api.listEmulatorInstances();
    const active = state.instances.find((instance) => instance.active);
    if (active) state.currentInstance = active.id;
  } catch {
    // The toolbar still shows the default entry when the list is unavailable.
    return;
  }
  const next = `${state.currentInstance}|${state.instances
    .map((instance) => `${instance.id}:${instance.label}:${instance.running}:${instance.active}`)
    .join("|")}`;
  if (next !== snapshot) {
    // The Home card and its instance selector are rendered from state.
    renderShell();
    return;
  }
  const list = state.instances.length
    ? state.instances
    : [{ id: "default", label: "Primary", running: !!state.info?.emulator.running, active: true }];
  const choices = list.map(
    (instance): [string, string] => [
      instance.id,
      `${instance.label}${instance.running ? "" : ` · ${t("mgr.stopped")}`}`,
    ],
  );
  root.querySelectorAll<HTMLElement>("#emulator-instance-select, #home-instance-select").forEach((el) => {
    if (el instanceof HTMLSelectElement) {
      el.innerHTML = list
        .map(
          (instance) =>
            `<option value="${esc(instance.id)}"${instance.id === state.currentInstance ? " selected" : ""}>${esc(instance.label)}${instance.running ? "" : " · off"}</option>`,
        )
        .join("");
      el.value = state.currentInstance;
      return;
    }
    el.innerHTML = uiSelectOptions(choices, state.currentInstance);
    (el as unknown as { value: string }).value = state.currentInstance;
    primeMaterialSelects();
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
    // Host-aware memory ceiling / presets (newer backend command; optional).
    void api
      .memoryLimits()
      .then((limits) => {
        state.memoryLimits = limits;
        if (state.configOpen) renderShell();
      })
      .catch(() => undefined);
    // Current userdata size vs. the configured size (auto-expand hint).
    void api
      .storageInfo()
      .then((info) => {
        state.storageInfo = info;
        if (state.configOpen) renderShell();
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

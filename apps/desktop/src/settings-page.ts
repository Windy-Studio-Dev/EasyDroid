// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 EasyDroid contributors

/**
 * MuMu-style settings page: a vertical category rail on the left, the selected
 * category's controls on the right.
 *
 * Why this layout instead of one long scrolling list of cards: the emulator has
 * grown past twenty settings spread over performance, display, storage, network
 * and developer concerns. A single column means the user scrolls past the
 * things they do not care about to reach the one they do. MuMu solved this with
 * categories, and so does this.
 *
 * The page is rendered from a declarative section list, so adding a category is
 * a data change rather than an HTML edit, and the selected category survives a
 * re-render (it lives in `state.settingsSection`).
 */

import { icon, type IconName } from "./icons";
import { t } from "./i18n";
import type { AppConfig, AppInfo } from "./types";

/** One category in the left rail. */
export interface SettingsSection {
  /** Stable id, persisted in `state.settingsSection`. */
  id: string;
  /** Localised label. */
  label: () => string;
  /** Icon name from the app's icon set. */
  icon: IconName;
}

/** Escape untrusted text for interpolation into HTML. */
function esc(value: string): string {
  return value.replace(/[&<>"']/g, (c) =>
    c === "&" ? "&amp;" : c === "<" ? "&lt;" : c === ">" ? "&gt;" : c === '"' ? "&quot;" : "&#39;",
  );
}

/** The categories, in rail order. */
export function settingsSections(): SettingsSection[] {
  return [
    { id: "performance", label: () => t("settings.secPerformance"), icon: "cpu" },
    { id: "display", label: () => t("settings.secDisplay"), icon: "monitor" },
    { id: "storage", label: () => t("settings.secStorage"), icon: "folder" },
    { id: "network", label: () => t("settings.secNetwork"), icon: "globe" },
    { id: "appearance", label: () => t("settings.secAppearance"), icon: "palette" },
    { id: "about", label: () => t("settings.secAbout"), icon: "info" },
  ];
}

/**
 * Render the settings page.
 *
 * `section` is the currently selected category; an unknown value falls back to
 * the first one so a stale persisted id cannot produce an empty page.
 */
export function renderSettingsPage(
  section: string,
  config: AppConfig,
  info: AppInfo,
  dataLocation: { root: string; freeMb: number | null; relocated: boolean } | null,
  prefs: { locale: string; theme: string; style: string },
): string {
  const sections = settingsSections();
  const active = sections.find((s) => s.id === section) ?? sections[0];

  const rail = sections
    .map(
      (s) => `
      <button class="settings-rail-item ${s.id === active.id ? "is-active" : ""}"
              data-settings-section="${esc(s.id)}">
        ${icon(s.icon, 15)}
        <span>${esc(s.label())}</span>
      </button>`,
    )
    .join("");

  return `
  <div class="settings-layout">
    <nav class="settings-rail" aria-label="${esc(t("settings.title"))}">${rail}</nav>
    <div class="settings-panel">
      ${renderSection(active.id, config, info, dataLocation, prefs)}
    </div>
  </div>`;
}

/** Dispatch to the per-category body. */
function renderSection(
  id: string,
  config: AppConfig,
  info: AppInfo,
  dataLocation: { root: string; freeMb: number | null; relocated: boolean } | null,
  prefs: { locale: string; theme: string; style: string },
): string {
  switch (id) {
    case "performance":
      return performanceSection(config, info);
    case "display":
      return displaySection(config);
    case "storage":
      return storageSection(info, dataLocation);
    case "network":
      return networkSection(config);
    case "appearance":
      return appearanceSection(prefs);
    default:
      return aboutSection(info);
  }
}

/** A labelled row: title + optional hint on the left, control on the right. */
function row(label: string, control: string, hint?: string): string {
  return `
    <div class="settings-row">
      <div class="settings-row-label">
        <div class="settings-row-title">${esc(label)}</div>
        ${hint ? `<div class="settings-row-hint">${esc(hint)}</div>` : ""}
      </div>
      <div class="settings-row-control">${control}</div>
    </div>`;
}

/** A segmented control (MuMu uses these for small enumerations). */
export function segmented(name: string, options: { value: string; label: string }[], current: string): string {
  const buttons = options
    .map(
      (o) => `
      <button class="segmented-item ${o.value === current ? "is-active" : ""}"
              data-segmented="${esc(name)}" data-value="${esc(o.value)}">${esc(o.label)}</button>`,
    )
    .join("");
  return `<div class="segmented" data-segmented-group="${esc(name)}">${buttons}</div>`;
}

/** A numeric stepper with unit suffix. */
function stepper(name: string, value: number, min: number, max: number, step: number, unit: string): string {
  return `
    <div class="stepper">
      <button class="stepper-btn" data-stepper="${esc(name)}" data-delta="${-step}">−</button>
      <input class="stepper-input" id="stepper-${esc(name)}" data-stepper-input="${esc(name)}"
             type="number" min="${min}" max="${max}" step="${step}" value="${value}" />
      <span class="stepper-unit">${esc(unit)}</span>
      <button class="stepper-btn" data-stepper="${esc(name)}" data-delta="${step}">+</button>
    </div>`;
}

function performanceSection(config: AppConfig, info: AppInfo): string {
  const cores = config.cpuCores ?? 4;
  const memory = config.ramMb ?? 4096;
  return `
    <h2 class="settings-title">${esc(t("settings.secPerformance"))}</h2>
    <p class="settings-subtitle">${esc(t("settings.performanceHint"))}</p>

    ${row(t("config.cpuCores"), stepper("cpu_cores", cores, 1, Math.max(8, navigator.hardwareConcurrency), 1, t("settings.cores")), t("settings.cpuCoresHint"))}
    ${row(t("config.memory"), stepper("memory_mb", memory, 1024, 16384, 512, "MB"), t("settings.memoryHint"))}
    ${row(
      t("config.accel"),
      segmented(
        "accel",
        [
          { value: "whpx", label: t("config.accelWhpx") },
          { value: "tcg", label: t("config.accelTcg") },
        ],
        config.accel,
      ),
      t("settings.accelHint"),
    )}

    <div class="settings-divider"></div>
    <h3 class="settings-group-title">${esc(t("settings.hardwareAccel"))}</h3>
    ${hardwareAccelBlock(info)}
  `;
}

/**
 * The virtualization status block.
 *
 * Shares the banner's vocabulary but sits inline here, because a user who
 * opened "Performance" is exactly the user who wants to fix acceleration.
 */
function hardwareAccelBlock(info: AppInfo): string {
  const whpx = info.environment.whpxLibraryPresent;
  const dot = whpx ? "settings-dot-ok" : "settings-dot-warn";
  const text = whpx ? t("settings.whpxReady") : t("settings.whpxMissing");
  return `
    <div class="settings-status">
      <span class="settings-dot ${dot}"></span>
      <span class="settings-status-text">${esc(text)}</span>
      ${whpx ? "" : `<button class="btn-primary btn-sm ml-auto" id="btn-fix-virt">${esc(t("virt.fix"))}</button>`}
    </div>`;
}

function displaySection(config: AppConfig): string {
  return `
    <h2 class="settings-title">${esc(t("settings.secDisplay"))}</h2>
    <p class="settings-subtitle">${esc(t("settings.displayHint"))}</p>

    ${row(
      t("settings.resolution"),
      segmented(
        "resolution",
        [
          { value: "1280x720", label: "1280×720" },
          { value: "1024x576", label: "1024×576" },
          { value: "1600x900", label: "1600×900" },
          { value: "1920x1080", label: "1920×1080" },
        ],
        String(config.resolution),
      ),
      t("settings.resolutionHint"),
    )}
    ${row(t("settings.density"), stepper("density", 320, 120, 640, 20, "dpi"))}
    ${row(
      t("settings.orientation"),
      segmented(
        "orientation",
        [
          { value: "portrait", label: t("settings.portrait") },
          { value: "landscape", label: t("settings.landscape") },
        ],
        "landscape",
      ),
    )}
    <div class="settings-divider"></div>
    ${row(
      t("settings.vsync"),
      segmented(
        "vsync",
        [
          { value: "on", label: t("settings.enable") },
          { value: "off", label: t("settings.disable") },
        ],
        "on",
      ),
      t("settings.vsyncHint"),
    )}
  `;
}

function storageSection(
  info: AppInfo,
  dataLocation: { root: string; freeMb: number | null; relocated: boolean } | null,
): string {
  const free =
    dataLocation?.freeMb != null
      ? t("settings.freeSpace", { gb: Math.round((dataLocation.freeMb / 1024) * 10) / 10 })
      : "";
  return `
    <h2 class="settings-title">${esc(t("settings.secStorage"))}</h2>
    <p class="settings-subtitle">${esc(t("settings.moveDataHint"))}</p>

    ${row(
      t("settings.dataDir"),
      `<span class="settings-path" title="${esc(info.dirs.root)}">${esc(info.dirs.root)}</span>`,
      free,
    )}
    ${row(
      t("settings.imageDir"),
      `<span class="settings-path" title="${esc(info.dirs.images)}">${esc(info.dirs.images)}</span>`,
    )}

    <div class="settings-actions">
      <button class="btn-ghost btn-sm" id="btn-open-data">${icon("folder", 14)}${esc(t("settings.openDir"))}</button>
      <button class="btn-ghost btn-sm" id="btn-move-data">${icon("move", 14)}${esc(t("settings.moveData"))}</button>
      ${dataLocation?.relocated ? `<button class="btn-ghost btn-sm" id="btn-reset-data">${icon("refresh", 14)}${esc(t("settings.resetData"))}</button>` : ""}
    </div>
  `;
}

function networkSection(config: AppConfig): string {
  return `
    <h2 class="settings-title">${esc(t("settings.secNetwork"))}</h2>
    <p class="settings-subtitle">${esc(t("settings.networkHint"))}</p>

    ${row(
      t("config.adbEnabled"),
      segmented(
        "adb_enabled",
        [
          { value: "on", label: t("settings.enable") },
          { value: "off", label: t("settings.disable") },
        ],
        config.adbEnabled ? "on" : "off",
      ),
      t("settings.adbHint"),
    )}
    ${row(t("settings.adbPort"), stepper("adb_port", config.adbPort ?? 5555, 1024, 65535, 1, ""))}
    ${row(
      t("settings.proxy"),
      `<input class="input" id="input-proxy" placeholder="http://127.0.0.1:7890" value="${esc("")}" />`,
      t("settings.proxyHint"),
    )}
  `;
}

function appearanceSection(prefs: { locale: string; theme: string; style: string }): string {
  return `
    <h2 class="settings-title">${esc(t("settings.secAppearance"))}</h2>
    <p class="settings-subtitle">${esc(t("settings.appearanceHint"))}</p>

    ${row(
      t("settings.language"),
      segmented(
        "locale",
        [
          { value: "zh", label: "简体中文" },
          { value: "en", label: "English" },
        ],
        prefs.locale,
      ),
    )}
    ${row(
      t("settings.theme"),
      segmented(
        "theme",
        [
          { value: "system", label: t("settings.themeSystem") },
          { value: "dark", label: t("settings.themeDark") },
          { value: "light", label: t("settings.themeLight") },
        ],
        prefs.theme,
      ),
    )}
    ${row(
      t("settings.style"),
      segmented(
        "style",
        [
          { value: "auto", label: t("settings.styleAuto") },
          { value: "material", label: t("settings.styleMaterial") },
          { value: "fluent", label: t("settings.styleFluent") },
          { value: "liquid", label: t("settings.styleLiquid") },
        ],
        prefs.style,
      ),
      t("settings.styleHint"),
    )}
  `;
}

function aboutSection(info: AppInfo): string {
  return `
    <h2 class="settings-title">${esc(t("settings.secAbout"))}</h2>
    <p class="settings-subtitle">${esc(t("settings.aboutHint"))}</p>

    ${row(t("about.version"), `<span class="settings-path">${esc(info.appVersion ?? "—")}</span>`)}
    ${row(t("about.qemu"), `<span class="settings-path">${esc(info.environment.qemuVersion ?? "—")}</span>`)}
    ${row(t("about.platform"), `<span class="settings-path">${esc(info.environment.cpuVendor ?? "—")}</span>`)}
  `;
}

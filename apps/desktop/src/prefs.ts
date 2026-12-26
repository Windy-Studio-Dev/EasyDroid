// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 EasyDroid contributors

/**
 * Persistent UI preferences (theme + language) and the theme applier.
 *
 * The theme is applied as a `data-theme` attribute on `<html>`. Tailwind reads
 * the same attribute (`darkMode: ["selector", '[data-theme="dark"]']`), and the
 * CSS variables in `styles.css` are declared per attribute value, so a single
 * assignment switches every colour at once: no `dark:` variants to keep in
 * sync, no media query fighting the explicit choice.
 */

export type Theme = "system" | "light" | "dark";
export type Locale = "zh" | "en";
/** Visual language for the UI, independent of light/dark. */
export type StylePref = "auto" | "material" | "fluent" | "liquid";
export type ResolvedStyle = "material" | "fluent" | "liquid";

// Official Fluent 2 theme tokens (Microsoft, MIT). `setTheme` installs the
// token custom properties that the Fluent web components read internally.
import { setTheme } from "@fluentui/web-components/theme/index.js";
import { webDarkTheme, webLightTheme } from "@fluentui/tokens";

const KEY = "easydroid.prefs";

export interface Prefs {
  theme: Theme;
  style: StylePref;
  locale: Locale;
}

const systemDark = (): boolean =>
  window.matchMedia("(prefers-color-scheme: dark)").matches;

export function loadPrefs(): Prefs {
  try {
    const raw = localStorage.getItem(KEY);
    if (raw) {
      const parsed = JSON.parse(raw) as Partial<Prefs>;
      return {
        theme:
          parsed.theme === "light" || parsed.theme === "dark" || parsed.theme === "system"
            ? parsed.theme
            : "system",
        style:
          parsed.style === "material" ||
          parsed.style === "fluent" ||
          parsed.style === "liquid" ||
          parsed.style === "auto"
            ? parsed.style
            : "auto",
        locale: parsed.locale === "en" ? "en" : "zh",
      };
    }
  } catch {
    /* ignore malformed preferences */
  }
  return { theme: "system", style: "auto", locale: "zh" };
}

export function savePrefs(prefs: Prefs): void {
  try {
    localStorage.setItem(KEY, JSON.stringify(prefs));
  } catch {
    /* private mode / quota: the choice still applies for this session */
  }
}

/** The theme that is actually rendered for a preference value. */
export function resolvedTheme(theme: Theme): "light" | "dark" {
  if (theme === "light" || theme === "dark") return theme;
  return systemDark() ? "dark" : "light";
}

export function applyTheme(theme: Theme): "light" | "dark" {
  const resolved = resolvedTheme(theme);
  const root = document.documentElement;
  root.dataset.theme = resolved;
  root.dataset.themePreference = theme;
  // Native widgets (scrollbars, form controls, select popups) follow this.
  root.style.colorScheme = resolved;
  // Fluent web components read Fluent 2 design tokens from adopted styles.
  setTheme(resolved === "dark" ? webDarkTheme : webLightTheme);
  return resolved;
}

/**
 * Pick a visual language from the host reported by the webview.
 *
 * The user can override this in Settings; "auto" exists so the same build
 * looks native on Windows, macOS and Linux/Android without a rebuild.
 */
export function detectHostStyle(): ResolvedStyle {
  const uaData = (
    navigator as Navigator & {
      userAgentData?: { platform?: string };
    }
  ).userAgentData;
  const platform = `${uaData?.platform ?? ""} ${navigator.platform ?? ""}`.toLowerCase();
  const userAgent = navigator.userAgent.toLowerCase();

  if (/mac|iphone|ipad|ipod/.test(platform) || /macintosh|iphone|ipad/.test(userAgent)) {
    return "liquid";
  }
  if (/win/.test(platform) || /windows/.test(userAgent)) {
    return "fluent";
  }
  if (/android|linux/.test(platform) || /android|linux/.test(userAgent)) {
    return "material";
  }
  return "material";
}

export function resolveStyle(style: StylePref): ResolvedStyle {
  return style === "auto" ? detectHostStyle() : style;
}

/**
 * Apply the visual language as `data-style` on <html>. `data-theme` keeps
 * handling light/dark, so the two choices compose without multiplying
 * attribute combinations in CSS.
 */
export function applyStyle(style: StylePref): ResolvedStyle {
  const resolved = resolveStyle(style);
  const root = document.documentElement;
  root.dataset.style = resolved;
  root.dataset.stylePreference = style;
  return resolved;
}

/**
 * Watch the OS colour scheme. Only fires the callback while the preference is
 * "system", so an explicit light/dark choice is never overridden.
 */
export function watchSystemTheme(onChange: (resolved: "light" | "dark") => void): void {
  const query = window.matchMedia("(prefers-color-scheme: dark)");
  const handler = () => {
    if (document.documentElement.dataset.themePreference === "system") {
      onChange(applyTheme("system"));
    }
  };
  if (typeof query.addEventListener === "function") {
    query.addEventListener("change", handler);
  } else {
    // Older WebView2 builds only expose the legacy listener.
    (query as MediaQueryList & { addListener?: (fn: () => void) => void }).addListener?.(
      handler,
    );
  }
}

/** Extra per-device preferences that do not live in the backend AppConfig. */
export interface DevicePrefs {
  performanceMode: "balanced" | "high" | "save";
  nvidiaHighPerf: boolean;
  smartMemory: boolean;
  fps: number;
  soundBackground: boolean;
  soundDuck: boolean;
  mic: string;
  speaker: string;
  networkMode: "nat" | "bridge" | "off";
  proxy: string;
  brand: string;
  model: string;
  deviceName: string;
  imei: string;
  phone: string;
  gpuModel: string;
  root: boolean;
  usbDebug: boolean;
  wirelessAdb: boolean;
  showTouches: boolean;
  fastBoot: boolean;
  keepAlive: boolean;
  fileAssoc: boolean;
  usbConnect: boolean;
  exitAction: "ask" | "shutdown" | "background";
  timezone: string;
}

const DEVICE_KEY = "easydroid.devicePrefs";

export function defaultDevicePrefs(): DevicePrefs {
  return {
    performanceMode: "balanced",
    nvidiaHighPerf: false,
    smartMemory: true,
    fps: 60,
    soundBackground: true,
    soundDuck: false,
    mic: "default",
    speaker: "default",
    networkMode: "nat",
    proxy: "",
    brand: "EasyDroid",
    model: "P50",
    deviceName: "EasyDroid 12",
    imei: "",
    phone: "",
    gpuModel: "Adreno (TM) 640",
    root: false,
    usbDebug: true,
    wirelessAdb: false,
    showTouches: false,
    fastBoot: true,
    keepAlive: true,
    fileAssoc: true,
    usbConnect: false,
    exitAction: "ask",
    timezone: "Asia/Shanghai",
  };
}

export function loadDevicePrefs(): DevicePrefs {
  try {
    const raw = localStorage.getItem(DEVICE_KEY);
    if (raw) return { ...defaultDevicePrefs(), ...(JSON.parse(raw) as Partial<DevicePrefs>) };
  } catch {
    /* ignore malformed preferences */
  }
  return defaultDevicePrefs();
}

export function saveDevicePrefs(prefs: DevicePrefs): void {
  try {
    localStorage.setItem(DEVICE_KEY, JSON.stringify(prefs));
  } catch {
    /* private mode / quota */
  }
}

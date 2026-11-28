// SPDX-License-Identifier: GPL-2.0-or-later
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

const KEY = "easydroid.prefs";

export interface Prefs {
  theme: Theme;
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
        locale: parsed.locale === "en" ? "en" : "zh",
      };
    }
  } catch {
    /* ignore malformed preferences */
  }
  return { theme: "system", locale: "zh" };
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

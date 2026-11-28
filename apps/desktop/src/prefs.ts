// SPDX-License-Identifier: MIT
// Copyright (c) 2026 EasyDroid contributors

/** Persistent UI preferences (theme + language). */

export type Theme = "system" | "light" | "dark";
export type Locale = "zh" | "en";

const KEY = "easydroid.prefs";

export interface Prefs {
  theme: Theme;
  locale: Locale;
}

export function loadPrefs(): Prefs {
  try {
    const raw = localStorage.getItem(KEY);
    if (raw) {
      const parsed = JSON.parse(raw) as Partial<Prefs>;
      return {
        theme:
          parsed.theme === "light" || parsed.theme === "dark" ? parsed.theme : "system",
        locale: parsed.locale === "en" ? "en" : "zh",
      };
    }
  } catch {
    /* ignore malformed preferences */
  }
  return { theme: "system", locale: "zh" };
}

export function savePrefs(prefs: Prefs): void {
  localStorage.setItem(KEY, JSON.stringify(prefs));
}

export function applyTheme(theme: Theme): void {
  const root = document.documentElement;
  if (theme === "light") {
    root.classList.remove("dark");
  } else if (theme === "dark") {
    root.classList.add("dark");
  } else {
    const prefersLight = window.matchMedia("(prefers-color-scheme: light)").matches;
    root.classList.toggle("dark", !prefersLight);
  }
}

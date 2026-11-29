// SPDX-License-Identifier: GPL-2.0-or-later
// Copyright (c) 2026 EasyDroid contributors

/** Small toast helper shared by every page. */

export type ToastLevel = "info" | "success" | "warn" | "error";

let host: HTMLDivElement | null = null;

function ensureHost(): HTMLDivElement {
  if (host && document.body.contains(host)) return host;
  host = document.createElement("div");
  host.className = "fixed top-5 right-5 z-[100] flex flex-col gap-2";
  document.body.appendChild(host);
  return host;
}

export function toast(message: string, level: ToastLevel = "info"): void {
  const container = ensureHost();
  const el = document.createElement("div");
  const tone =
    level === "error"
      ? "border-danger/40"
      : level === "warn"
        ? "border-amber-500/40"
        : level === "success"
          ? "border-emerald-500/40"
          : "border-surface-border";
  el.className = `toast ${tone}`;
  el.innerHTML = `<span class="flex-1 leading-snug">${escapeHtml(message)}</span>`;

  if (level === "error") {
    const action = document.createElement("a");
    action.href = "https://github.com/Windy-Xiaofei/EasyDroid/issues/new";
    action.target = "_blank";
    action.rel = "noreferrer";
    action.className = "text-accent hover:text-accent-hover text-[12px] whitespace-nowrap";
    action.textContent = "反馈";
    el.appendChild(action);
  }

  container.appendChild(el);
  window.setTimeout(() => {
    el.style.opacity = "0";
    el.style.transition = "opacity 0.2s ease";
    window.setTimeout(() => el.remove(), 220);
  }, level === "error" ? 9000 : 3600);
}

export function escapeHtml(value: unknown): string {
  return String(value ?? "").replace(
    /[&<>"']/g,
    (char) =>
      ({
        "&": "&amp;",
        "<": "&lt;",
        ">": "&gt;",
        '"': "&quot;",
        "'": "&#39;",
      })[char] ?? char,
  );
}

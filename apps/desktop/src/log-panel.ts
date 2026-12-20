// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 EasyDroid contributors

/**
 * Live log view shown while the emulator starts.
 *
 * The emulator writes two streams: the launcher's own QEMU stdout/stderr and
 * the guest's kernel serial console. During the first thirty seconds those are
 * the only evidence of what is happening - the screen is still black, and
 * without them "is it booting or is it hung?" is unanswerable. This panel tails
 * both, follows the newest line, and colourises the lines that matter (panic,
 * error, warning) so a failure is visible without reading every line.
 */

import { api } from "./api";
import { icon } from "./icons";
import { t } from "./i18n";

/** Which stream the panel is showing. */
export type LogKind = "qemu" | "serial";

/** How often to re-read the tail while the panel is open, in ms. */
const POLL_INTERVAL = 1000;

/** Lines requested per poll. Matches `tail_log`'s own cap. */
const TAIL_LINES = 300;

let timer: number | null = null;
let currentKind: LogKind = "qemu";
let follow = true;
let lastText = "";

/** Escape untrusted text (log content) for HTML interpolation. */
function esc(value: string): string {
  return value.replace(/[&<>"']/g, (c) =>
    c === "&" ? "&amp;" : c === "<" ? "&lt;" : c === ">" ? "&gt;" : c === '"' ? "&quot;" : "&#39;",
  );
}

/** Classify a log line so the panel can colour it. */
function lineClass(line: string): string {
  const l = line.toLowerCase();
  if (l.includes("panic") || l.includes("fatal") || l.includes("segfault")) return "log-line-error";
  if (l.includes("error") || l.includes("failed") || l.includes("e/")) return "log-line-warn";
  if (l.includes("warn") || l.includes(" w/")) return "log-line-warn";
  if (l.includes("boot_completed") || l.includes("finishbooting")) return "log-line-ok";
  return "";
}

/** Render the log panel shell. */
export function logPanel(): string {
  return `
  <div class="log-panel" id="log-panel">
    <div class="log-header">
      <div class="log-tabs">
        <button class="log-tab ${currentKind === "qemu" ? "is-active" : ""}" data-log-kind="qemu">
          ${esc(t("log.qemu"))}
        </button>
        <button class="log-tab ${currentKind === "serial" ? "is-active" : ""}" data-log-kind="serial">
          ${esc(t("log.serial"))}
        </button>
      </div>
      <div class="log-actions">
        <button class="log-action ${follow ? "is-active" : ""}" id="log-follow"
                title="${esc(t("log.followHint"))}">${icon("arrow-down", 13)}${esc(t("log.follow"))}</button>
        <button class="log-action" id="log-copy" title="${esc(t("log.copyHint"))}">${icon("copy", 13)}</button>
        <button class="log-action" id="log-close" title="${esc(t("log.closeHint"))}">${icon("x", 13)}</button>
      </div>
    </div>
    <pre class="log-body" id="log-body">${esc(lastText || t("log.empty"))}</pre>
  </div>`;
}

/** Start polling. Safe to call twice. */
export function startLogPolling(): void {
  stopLogPolling();
  void refresh();
  timer = window.setInterval(() => void refresh(), POLL_INTERVAL);
}

/** Stop polling. */
export function stopLogPolling(): void {
  if (timer !== null) {
    window.clearInterval(timer);
    timer = null;
  }
}

/** Switch the visible stream. */
export function setLogKind(kind: LogKind): void {
  currentKind = kind;
  lastText = "";
  void refresh();
}

/** Whether the panel is currently open. */
export function isLogOpen(): boolean {
  return document.getElementById("log-panel") !== null;
}

/** Read one tail and repaint the body in place (no full re-render). */
async function refresh(): Promise<void> {
  const body = document.getElementById("log-body");
  if (!body) {
    stopLogPolling();
    return;
  }
  try {
    const tail = await api.tailLog(currentKind, TAIL_LINES);
    const text = tail.content;
    if (text === lastText) return;
    lastText = text;
    body.innerHTML = text
      .split("\n")
      .map((line: string) => {
        const cls = lineClass(line);
        return cls ? `<span class="${cls}">${esc(line)}</span>` : esc(line);
      })
      .join("\n");
    if (follow) body.scrollTop = body.scrollHeight;
  } catch (error) {
    body.textContent = `${t("log.unavailable")}: ${String(error)}`;
  }
}

/** Copy the visible text to the clipboard. */
export async function copyLog(): Promise<void> {
  try {
    await navigator.clipboard.writeText(lastText);
  } catch {
    /* clipboard denied: nothing useful to do */
  }
}

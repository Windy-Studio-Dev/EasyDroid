// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 EasyDroid contributors

/**
 * In-window startup log viewer for the emulator window.
 *
 * Two tabs: QEMU's own startup output and the kernel serial log. While the
 * panel is open the active tab is re-read through `tail_log` every 800 ms.
 * The host page hides the native crosvm pane for the panel's lifetime; this
 * module only owns the webview UI and the polling.
 */

import { api, errorText } from "./api";
import { icon } from "./icons";
import type { LogTail } from "./types";

export interface LogPanelOptions {
  onClose: () => void;
}

export interface LogPanelHandle {
  destroy(): void;
}

type LogKind = "qemu" | "serial";

interface TabDef {
  kind: LogKind;
  label: string;
  tag: string;
  emptyTitle: string;
  emptyBody: string;
}

const TABS: TabDef[] = [
  {
    kind: "qemu",
    label: "启动日志",
    tag: "QEMU",
    emptyTitle: "暂无启动日志",
    emptyBody: "模拟器启动后，QEMU 的输出会实时显示在这里。",
  },
  {
    kind: "serial",
    label: "串口日志",
    tag: "SERIAL",
    emptyTitle: "暂无串口日志",
    emptyBody: "内核和 Android 的串口输出会在模拟器启动后显示在这里。",
  },
];

const REFRESH_MS = 800;
const TAIL_LINES = 300;

interface TabState {
  data: LogTail | null;
  error: string;
  loading: boolean;
}

function esc(value: unknown): string {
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

function tabDef(kind: LogKind): TabDef {
  return TABS.find((tab) => tab.kind === kind) ?? TABS[0];
}

function levelOf(line: string): "error" | "warn" | null {
  if (/\b(fatal|panic|error|exception|failed|failure)\b/i.test(line)) return "error";
  if (/\b(warn|warning)\b/i.test(line)) return "warn";
  return null;
}

export function mountLogPanel(container: HTMLElement, options: LogPanelOptions): LogPanelHandle {
  let active: LogKind = "qemu";
  let destroyed = false;
  let follow = true;
  let timer = 0;
  let renderKey = "";
  const state: Record<LogKind, TabState> = {
    qemu: { data: null, error: "", loading: false },
    serial: { data: null, error: "", loading: false },
  };
  const inflight: Record<LogKind, boolean> = { qemu: false, serial: false };

  container.innerHTML = shell();

  const view = container.querySelector<HTMLElement>("#lg-view")!;
  const jump = container.querySelector<HTMLElement>("[data-lg='jump']")!;
  const pathEl = container.querySelector<HTMLElement>("[data-lg-path]")!;
  const metaEl = container.querySelector<HTMLElement>("[data-lg-meta]")!;
  const tabButtons = Array.from(container.querySelectorAll<HTMLElement>("[data-lg-tab]"));

  function shell(): string {
    return `<div class="em-panel__inner lg">
      <header class="em-panel-head">
        <div class="em-panel-head__title">
          <span class="em-panel-head__glyph">${icon("terminal", 18)}</span>
          <div class="em-panel-head__text">
            <h2>启动日志</h2>
            <p>QEMU 启动输出与内核串口日志，实时刷新，无需切换窗口</p>
          </div>
        </div>
        <div class="em-panel-head__actions">
          <span class="lg-live"><i></i>自动刷新</span>
          <button type="button" class="em-panel-icon-btn" data-lg="refresh" title="立即刷新" aria-label="立即刷新">${icon("refresh", 16)}</button>
          <button type="button" class="em-panel-close" data-lg="close" title="关闭面板 (Esc)" aria-label="关闭启动日志">${icon("x", 18)}</button>
        </div>
      </header>
      <div class="lg-tabs" role="tablist" aria-label="日志类型">
        ${TABS.map(
          (tab) =>
            `<button type="button" class="lg-tab" role="tab" data-lg-tab="${tab.kind}" aria-selected="false"><span>${tab.label}</span><em>${tab.tag}</em></button>`,
        ).join("")}
      </div>
      <div class="lg-view-wrap">
        <div class="lg-view" id="lg-view" role="tabpanel" tabindex="0" aria-label="日志内容"></div>
        <button type="button" class="lg-jump" data-lg="jump" hidden>${icon("arrow-down", 14)}<span>跳到最新</span></button>
      </div>
      <footer class="lg-foot">
        <span class="lg-path" data-lg-path></span>
        <span class="lg-meta" data-lg-meta></span>
      </footer>
    </div>`;
  }

  function renderTabs(): void {
    for (const button of tabButtons) {
      const selected = button.dataset.lgTab === active;
      button.setAttribute("aria-selected", String(selected));
      button.classList.toggle("is-active", selected);
    }
    view.setAttribute("aria-label", `${tabDef(active).label}内容`);
  }

  function renderFooter(): void {
    const tab = state[active];
    const path = tab.data?.path ?? "";
    pathEl.textContent = path;
    pathEl.title = path;
    metaEl.classList.toggle("is-error", Boolean(tab.error));
    if (tab.error) {
      metaEl.textContent = `刷新失败：${tab.error}`;
    } else if (tab.data) {
      metaEl.textContent = `最后 ${tab.data.lineCount} 行${tab.data.truncated ? "（已截断）" : ""} · 每 0.8 秒刷新`;
    } else {
      metaEl.textContent = "";
    }
  }

  function loadingState(def: TabDef): string {
    return `<div class="lg-empty lg-empty--loading"><span class="em-spinner"></span><strong>正在读取${def.label}…</strong></div>`;
  }

  function errorState(def: TabDef, error: string): string {
    return `<div class="lg-empty lg-empty--error">
      <span class="lg-empty__glyph">${icon("alert-triangle", 24)}</span>
      <strong>无法读取${def.label}</strong>
      <p>${esc(error)}</p>
      <button type="button" class="em-ghost-btn" data-lg="refresh">${icon("refresh", 14)} 重试</button>
    </div>`;
  }

  function emptyState(def: TabDef, error: string): string {
    return `<div class="lg-empty">
      <span class="lg-empty__glyph">${icon("terminal", 24)}</span>
      <strong>${def.emptyTitle}</strong>
      <p>${def.emptyBody}</p>
      ${error ? `<p class="lg-empty__err">刷新失败：${esc(error)}</p>` : ""}
      <button type="button" class="em-ghost-btn" data-lg="refresh">${icon("refresh", 14)} 重新读取</button>
    </div>`;
  }

  function updateJump(): void {
    const overflow = view.scrollHeight > view.clientHeight + 4;
    jump.hidden = follow || !overflow;
  }

  function scrollToLatest(): void {
    requestAnimationFrame(() => {
      if (destroyed) return;
      view.scrollTop = view.scrollHeight;
      updateJump();
    });
  }

  function renderLines(content: string, error: string): void {
    const fragment = document.createDocumentFragment();
    if (error) {
      const warn = document.createElement("div");
      warn.className = "lg-warn";
      warn.textContent = `刷新失败，下面仍是上一次读取到的内容：${error}`;
      fragment.appendChild(warn);
    }
    const lines = content.replace(/\r\n?/g, "\n").replace(/\n$/, "").split("\n");
    for (let index = 0; index < lines.length; index += 1) {
      const line = lines[index];
      const row = document.createElement("div");
      row.className = "lg-line";
      const level = levelOf(line);
      if (level) row.dataset.level = level;
      const no = document.createElement("span");
      no.className = "lg-line__no";
      no.textContent = String(index + 1);
      const text = document.createElement("span");
      text.className = "lg-line__text";
      text.textContent = line.length > 0 ? line : " ";
      row.append(no, text);
      fragment.appendChild(row);
    }
    view.replaceChildren(fragment);
  }

  function renderBody(force = false): void {
    const def = tabDef(active);
    const tab = state[active];
    let key: string;
    let isState = false;
    if (tab.error && !tab.data) {
      key = `${active}|error|${tab.error}`;
      isState = true;
    } else if (!tab.data) {
      key = `${active}|loading|${tab.loading}`;
      isState = true;
    } else if (!tab.data.content.trim()) {
      key = `${active}|empty|${tab.error}`;
      isState = true;
    } else {
      key = `${active}|data|${tab.data.content}|${tab.error}`;
    }
    if (!force && key === renderKey) {
      updateJump();
      return;
    }
    renderKey = key;
    view.classList.toggle("is-state", isState);
    if (tab.error && !tab.data) {
      view.innerHTML = errorState(def, tab.error);
    } else if (!tab.data) {
      view.innerHTML = loadingState(def);
    } else if (!tab.data.content.trim()) {
      view.innerHTML = emptyState(def, tab.error);
    } else {
      renderLines(tab.data.content, tab.error);
    }
    if (isState) follow = true;
    if (follow) scrollToLatest();
    updateJump();
    renderFooter();
  }

  async function load(kind: LogKind, manual = false): Promise<void> {
    if (destroyed || inflight[kind]) return;
    const tab = state[kind];
    inflight[kind] = true;
    if (!tab.data) {
      tab.loading = true;
      if (kind === active) renderBody(true);
    }
    try {
      const data = await api.tailLog(kind, TAIL_LINES);
      if (destroyed) return;
      const changed = !tab.data || tab.data.content !== data.content;
      tab.data = data;
      tab.error = "";
      tab.loading = false;
      if (kind === active) {
        if (changed || manual) renderBody(true);
        else renderFooter();
      }
    } catch (error) {
      if (destroyed) return;
      tab.error = errorText(error);
      tab.loading = false;
      if (kind === active) renderBody(true);
    } finally {
      inflight[kind] = false;
    }
  }

  function switchTab(kind: LogKind): void {
    if (kind === active || destroyed) return;
    active = kind;
    follow = true;
    renderKey = "";
    renderTabs();
    renderBody(true);
    void load(kind);
  }

  function onClick(event: MouseEvent): void {
    const target = (event.target as HTMLElement | null)?.closest<HTMLElement>(
      "[data-lg], [data-lg-tab]",
    );
    if (!target || !container.contains(target)) return;
    if (target.dataset.lgTab) {
      switchTab(target.dataset.lgTab as LogKind);
      return;
    }
    switch (target.dataset.lg) {
      case "close":
        options.onClose();
        break;
      case "refresh":
        void load(active, true);
        break;
      case "jump":
        follow = true;
        view.scrollTop = view.scrollHeight;
        updateJump();
        break;
      default:
        break;
    }
  }

  function onScroll(): void {
    follow = view.scrollHeight - view.scrollTop - view.clientHeight < 24;
    updateJump();
  }

  container.addEventListener("click", onClick);
  view.addEventListener("scroll", onScroll, { passive: true });

  renderTabs();
  renderBody(true);
  void load(active);
  timer = window.setInterval(() => void load(active), REFRESH_MS);

  return {
    destroy(): void {
      if (destroyed) return;
      destroyed = true;
      window.clearInterval(timer);
      container.removeEventListener("click", onClick);
      view.removeEventListener("scroll", onScroll);
      container.innerHTML = "";
    },
  };
}

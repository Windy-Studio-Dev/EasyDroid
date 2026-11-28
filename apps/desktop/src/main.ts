// SPDX-License-Identifier: MIT
// Copyright (c) 2026 EasyDroid contributors

import "./styles.css";
import { confirm, open } from "@tauri-apps/plugin-dialog";
import { api, errorText, isTauri } from "./api";
import { launchPlugin, type PluginHandle } from "./plugin-host";
import type {
  AppConfig,
  AppInfo,
  InstalledPlugin,
  LogTail,
  ReportPayload,
} from "./types";

type Tab = "dashboard" | "plugins" | "reports" | "settings";

const app = document.querySelector<HTMLDivElement>("#app");
if (!app) {
  throw new Error("missing #app root element");
}
const root = app;

const state = {
  tab: "dashboard" as Tab,
  info: null as AppInfo | null,
  bootError: "",
  busy: false,
  logKind: "qemu" as "qemu" | "serial",
  log: null as LogTail | null,
  lastCommand: "",
  logDraft: "",
  selectedLogPath: null as string | null,
  report: null as ReportPayload | null,
  reportBusy: false,
  translationZipPath: null as string | null,
  translationBusy: false,
  imagesZipPath: null as string | null,
  imagesBusy: false,
  pluginConsole: [] as string[],
  activePlugins: new Map<string, PluginHandle>(),
  polling: 0,
};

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

function byId<T extends HTMLElement>(id: string): T | null {
  return document.getElementById(id) as T | null;
}

function on(id: string, type: string, handler: (event: Event) => void): void {
  byId(id)?.addEventListener(type, handler);
}

function notify(message: string, level: "info" | "warn" | "error" = "info"): void {
  const node = document.createElement("div");
  node.className = `toast ${level}`;
  node.textContent = message;
  document.body.append(node);
  window.setTimeout(() => node.remove(), 4600);
}

function statusPill(running: boolean, pid: number | null): string {
  return running
    ? `<span class="pill running"><i></i>Running${pid ? ` · pid ${pid}` : ""}</span>`
    : `<span class="pill stopped"><i></i>Stopped</span>`;
}

function envRow(ok: boolean, label: string, detail: string): string {
  return `
    <div class="env-row">
      <span class="env-dot ${ok ? "ok" : "warn"}"></span>
      <div><strong>${esc(label)}</strong><span>${esc(detail)}</span></div>
    </div>`;
}

function shell(page: string): string {
  const info = state.info;
  const running = info?.emulator.running ?? false;
  const tabs: Array<{ id: Tab; label: string; hint: string }> = [
    { id: "dashboard", label: "Dashboard", hint: "runtime" },
    { id: "plugins", label: "Plugins", hint: "extensions" },
    { id: "reports", label: "Reports", hint: "diagnostics" },
    { id: "settings", label: "Settings", hint: "configuration" },
  ];
  const nav = tabs
    .map(
      (tab) => `
      <button class="nav-item ${state.tab === tab.id ? "active" : ""}" data-tab="${tab.id}">
        <span class="nav-label">${tab.label}</span>
        <span class="nav-hint">${tab.hint}</span>
      </button>`,
    )
    .join("");

  return `
  <div class="shell">
    <aside class="sidebar">
      <div class="brand">
        <div class="brand-mark">E</div>
        <div class="brand-text"><strong>EasyDroid</strong><span>Android on Windows</span></div>
      </div>
      <nav>${nav}</nav>
      <div class="sidebar-foot">
        <span class="pill ${running ? "running" : "stopped"}"><i></i>${running ? "Emulator up" : "Emulator down"}</span>
        <span class="version">v${esc(info?.appVersion ?? "")} · ${esc(info?.arch ?? "")}</span>
      </div>
    </aside>
    <main class="main">
      ${state.bootError ? `<div class="banner error">${esc(state.bootError)}</div>` : ""}
      ${page}
    </main>
  </div>`;
}

function dashboardPage(): string {
  const info = state.info!;
  const cfg = info.config;
  const env = info.environment;
  const running = info.emulator.running;

  const layer =
    env.translationLayerDir === null
      ? "No translation layer selected (ARM apps need one)"
      : `${env.translationLayerFiles} file(s) in ${env.translationLayerDir}`;

  return `
  <header class="page-head">
    <div>
      <p class="eyebrow">Emulator</p>
      <h1>Dashboard</h1>
      <p class="muted">QEMU with WHPX · ANGLE renderer · LineageOS images</p>
    </div>
    <div class="actions">
      <button class="primary" id="btn-start" ${running || state.busy ? "disabled" : ""}>${
        state.busy ? "Working…" : "Start emulator"
      }</button>
      <button class="ghost" id="btn-stop" ${!running || state.busy ? "disabled" : ""}>Stop</button>
      <button class="ghost" id="btn-refresh">Refresh</button>
    </div>
  </header>

  <section class="grid split">
    <article class="card">
      <div class="card-head"><h2>Runtime</h2>${statusPill(running, info.emulator.pid)}</div>
      <dl class="facts">
        <div><dt>Memory</dt><dd>${cfg.ramMb} MB</dd></div>
        <div><dt>CPU cores</dt><dd>${cfg.cpuCores}</dd></div>
        <div><dt>Resolution</dt><dd>${cfg.resolution.width} × ${cfg.resolution.height} @ ${cfg.resolution.dpi} dpi</dd></div>
        <div><dt>Renderer</dt><dd>${esc(cfg.renderer)}</dd></div>
        <div><dt>Accelerator</dt><dd>${esc(cfg.accel)}</dd></div>
        <div><dt>Translation layer</dt><dd>${esc(cfg.translationLayer === "none" ? "none" : cfg.translationLayer)}</dd></div>
        <div><dt>ADB forward</dt><dd>127.0.0.1:${cfg.adbPort} → 5555</dd></div>
        <div><dt>Images</dt><dd class="path">${esc(info.dirs.images)}</dd></div>
      </dl>
      <div class="command">
        <span>QEMU command preview</span>
        <code id="qemu-command">${esc(state.lastCommand || "Start the emulator to see the exact argv.")}</code>
      </div>
    </article>

    <article class="card">
      <div class="card-head"><h2>Environment</h2><button class="link" id="btn-refresh-env">Re-probe</button></div>
      <div class="env-list">
        ${envRow(env.qemuPresent, "QEMU", env.qemuVersion ?? env.qemuPath)}
        ${envRow(env.whpxLibraryPresent, "WHPX library", env.whpxLibraryPresent ? "WinHvPlatform.dll present (Hyper-V feature still required)" : "WinHvPlatform.dll missing; enable Windows Hypervisor Platform")}
        ${envRow(env.systemImagePresent, "System image", env.systemImagePresent ? "system.img found" : `${info.dirs.images} has no system.img`)}
        ${envRow(env.translationLayerFiles > 0, "Translation layer", layer)}
      </div>
      <p class="hint">libhoudini/libndk are proprietary and optional. Install a verified official archive from Settings; this repository never ships them.</p>
    </article>
  </section>

  <section class="card logs-card">
    <div class="card-head">
      <h2>Logs</h2>
      <div class="actions">
        <div class="tabs">
          <button class="tab ${state.logKind === "qemu" ? "active" : ""}" data-log="qemu">qemu.log</button>
          <button class="tab ${state.logKind === "serial" ? "active" : ""}" data-log="serial">serial.log</button>
        </div>
        <button class="link" id="btn-log-refresh">Reload</button>
        <button class="link" id="btn-open-logs">Open folder</button>
      </div>
    </div>
    <pre id="log-view" class="log-view"></pre>
    <div class="log-meta" id="log-meta"></div>
  </section>`;
}

function pluginCard(plugin: InstalledPlugin): string {
  const manifest = plugin.manifest;
  const chips = manifest.permissions.length
    ? manifest.permissions.map((permission) => `<span class="chip">${esc(permission.replace(/_/g, " "))}</span>`).join("")
    : `<span class="chip muted-chip">no permissions</span>`;
  return `
  <article class="card plugin-card">
    <div class="card-head">
      <div>
        <h3>${esc(manifest.name)} <span class="tag">v${esc(manifest.version)}</span></h3>
        <p class="mono muted">${esc(manifest.id)}</p>
      </div>
      <label class="switch" title="Enable or disable">
        <input type="checkbox" data-toggle="${esc(manifest.id)}" ${plugin.enabled ? "checked" : ""} />
        <span></span>
      </label>
    </div>
    <p class="plugin-desc">${esc(manifest.description || "No description provided.")}</p>
    <div class="chips">${chips}</div>
    <div class="plugin-foot">
      <button class="ghost small" data-run="${esc(manifest.id)}" ${plugin.enabled ? "" : "disabled"}>Run plugin</button>
      <span class="mono path" title="${esc(plugin.dir)}">${esc(manifest.author || manifest.license || "local plugin")}</span>
    </div>
  </article>`;
}

function pluginsPage(): string {
  const plugins = state.info!.plugins;
  const warnings = plugins.warnings
    .map((warning) => `<div class="banner warn">${esc(warning)}</div>`)
    .join("");
  const broken = plugins.broken.length
    ? `<section class="card">
        <div class="card-head"><h2>Unreadable plugins</h2></div>
        <ul class="broken-list">${plugins.broken
          .map(
            (item) => `<li><strong class="mono">${esc(item.dir)}</strong><span>${esc(item.error)}</span></li>`,
          )
          .join("")}</ul>
      </section>`
    : "";
  const cards = plugins.plugins.length
    ? `<section class="plugin-grid">${plugins.plugins.map(pluginCard).join("")}</section>`
    : `<section class="card empty">
        <h2>No plugins installed</h2>
        <p class="muted">A plugin is a folder containing <code>plugin.json</code> and a JavaScript entry point. Plugins run with the permissions they declare, enforced by the Rust host.</p>
      </section>`;

  return `
  <header class="page-head">
    <div>
      <p class="eyebrow">Extensions</p>
      <h1>Plugins</h1>
      <p class="muted">Local, MIT-licensed plugins with declarative permissions.</p>
    </div>
    <div class="actions">
      <button class="primary" id="btn-install-plugin">Install from folder</button>
      <button class="ghost" id="btn-open-plugins">Open folder</button>
    </div>
  </header>
  ${warnings}
  ${cards}
  ${broken}
  <section class="card console-card">
    <div class="card-head"><h2>Plugin console</h2><button class="link" id="btn-clear-console">Clear</button></div>
    <pre id="plugin-console" class="log-view small-log"></pre>
    <p class="hint">Plugins share the app webview in this version. Only install plugins you trust; a sandboxed runner is planned.</p>
  </section>`;
}

function reportsPage(): string {
  const report = state.report;
  const summary = report
    ? `
    <section class="card">
      <div class="card-head">
        <h2>${esc(report.report.classification.category.replace(/_/g, " "))}</h2>
        <span class="pill ${esc(report.report.classification.severity)}">${esc(report.report.classification.severity)}</span>
      </div>
      <p>${esc(report.report.classification.summary)}</p>
      <p class="mono muted">confidence ${Math.round(report.report.classification.confidence * 100)}% · ${esc(report.report.source.kind)} · ${report.report.source.line_count} lines</p>
      <div class="actions">
        <button class="ghost small" id="btn-open-report">Open report folder</button>
        <button class="ghost small" id="btn-copy-report">Copy Markdown</button>
      </div>
    </section>`
    : "";

  return `
  <header class="page-head">
    <div>
      <p class="eyebrow">Diagnostics</p>
      <h1>Reports</h1>
      <p class="muted">Turn logcat or a tombstone into a redacted, classified report for a GitHub issue.</p>
    </div>
    <button class="ghost" id="btn-open-reports">Open reports folder</button>
  </header>

  <section class="grid split">
    <article class="card">
      <div class="card-head"><h2>Input</h2><button class="link" id="btn-pick-log">Choose log file…</button></div>
      <textarea id="log-input" class="text-input" spellcheck="false" placeholder="Paste logcat output or a tombstone here…">${esc(state.logDraft)}</textarea>
      <p class="hint">${state.selectedLogPath ? `Selected file: <span class="mono">${esc(state.selectedLogPath)}</span>. Pasted text takes precedence.` : "Pasted text takes precedence over a chosen file."}</p>
      <button class="primary" id="btn-analyze" ${state.reportBusy ? "disabled" : ""}>${state.reportBusy ? "Analyzing…" : "Analyze"}</button>
    </article>

    <article class="card">
      <div class="card-head"><h2>What gets redacted</h2></div>
      <ul class="check-list">
        <li>Email addresses, IP addresses, phone numbers</li>
        <li>Windows and POSIX home paths</li>
        <li>Android serial numbers and JWT-like tokens</li>
      </ul>
      <p class="hint">Redaction is best effort. Review the Markdown before posting it publicly. The analyzer never uploads anything.</p>
      <p class="hint">Analysis runs locally in Rust; no external runtime or service is required.</p>
    </article>
  </section>

  ${summary}

  ${
    report
      ? `<section class="card">
          <div class="card-head"><h2>Markdown preview</h2><span class="mono muted">${esc(report.markdownPath)}</span></div>
          <pre class="report-preview">${esc(report.markdown)}</pre>
        </section>`
      : ""
  }`;
}

function settingsPage(): string {
  const cfg = state.info!.config;
  const env = state.info!.environment;
  const options = (values: Array<[string, string]>, current: string): string =>
    values
      .map(
        ([value, label]) =>
          `<option value="${esc(value)}" ${value === current ? "selected" : ""}>${esc(label)}</option>`,
      )
      .join("");

  return `
  <header class="page-head">
    <div>
      <p class="eyebrow">Configuration</p>
      <h1>Settings</h1>
      <p class="muted">Changes are saved to <span class="mono">${esc(state.info!.dirs.config)}</span>.</p>
    </div>
    <div class="actions">
      <button class="ghost" id="btn-settings-reset">Reset</button>
      <button class="primary" id="btn-save-settings">Save settings</button>
    </div>
  </header>

  <form id="settings-form" class="card form" onsubmit="return false">
    <div class="form-grid">
      <label class="field"><span>RAM (MB)</span><input id="set-ram" type="number" min="1024" max="65536" step="256" value="${cfg.ramMb}" /></label>
      <label class="field"><span>CPU cores</span><input id="set-cores" type="number" min="1" max="64" value="${cfg.cpuCores}" /></label>
      <label class="field"><span>ADB port</span><input id="set-adb" type="number" min="1024" max="65535" value="${cfg.adbPort}" /></label>
      <label class="field"><span>Renderer</span><select id="set-renderer">${options(
        [
          ["angle", "ANGLE (recommended)"],
          ["software", "Software fallback"],
        ],
        cfg.renderer,
      )}</select></label>
      <label class="field"><span>Accelerator</span><select id="set-accel">${options(
        [
          ["whpx", "WHPX (recommended)"],
          ["tcg", "TCG (very slow, debugging)"],
        ],
        cfg.accel,
      )}</select></label>
      <label class="field"><span>Translation layer</span><select id="set-translation">${options(
        [
          ["none", "None"],
          ["houdini", "libhoudini (Intel)"],
          ["libndk", "libndk (Google)"],
        ],
        cfg.translationLayer,
      )}</select></label>
      <label class="field"><span>Width</span><input id="set-width" type="number" min="320" max="3840" value="${cfg.resolution.width}" /></label>
      <label class="field"><span>Height</span><input id="set-height" type="number" min="320" max="2160" value="${cfg.resolution.height}" /></label>
      <label class="field"><span>DPI</span><input id="set-dpi" type="number" min="120" max="640" value="${cfg.resolution.dpi}" /></label>
    </div>

    <label class="check"><input id="set-headless" type="checkbox" ${cfg.headless ? "checked" : ""} /> <span>Headless display (QEMU <code>-display none</code>; use ADB for UI)</span></label>

    <div class="form-grid">
      <label class="field wide"><span>QEMU executable (optional override)</span><input id="set-qemu" type="text" placeholder="${esc(state.info!.dirs.qemu)}" value="${esc(cfg.qemuPath ?? "")}" /></label>
      <label class="field wide"><span>Images directory (optional override)</span><input id="set-images" type="text" placeholder="${esc(state.info!.dirs.images)}" value="${esc(cfg.imageDir ?? "")}" /></label>
    </div>

    <label class="field"><span>Extra QEMU arguments (one per line)</span><textarea id="set-extra" class="text-input small" spellcheck="false" placeholder="-device virtio-tablet-pci">${esc(cfg.extraQemuArgs.join("\n"))}</textarea></label>

    <p class="hint">WHPX requires the Windows feature “Windows Hypervisor Platform” and virtualization enabled in firmware. Restart the app after changing the QEMU path.</p>
  </form>

  <section class="card">
    <div class="card-head"><h2>Data directories</h2><span class="mono muted">${esc(state.info!.dirs.root)}</span></div>
    <div class="path-list">
      ${[
        ["images", state.info!.dirs.images],
        ["logs", state.info!.dirs.logs],
        ["reports", state.info!.dirs.reports],
        ["plugins", state.info!.dirs.plugins],
        ["translation", state.info!.dirs.translation],
      ]
        .map(
          ([label, path]) => `
          <div><span>${esc(label)}</span><code class="mono">${esc(path)}</code>
            <button class="link" data-open-path="${esc(path)}">Open</button></div>`,
        )
        .join("")}
    </div>
  </section>

  <section class="card">
    <div class="card-head">
      <h2>ARM translation layer</h2>
      <span class="pill ${env.translationLayerFiles > 0 ? "running" : "stopped"}"><i></i>${env.translationLayerFiles > 0 ? `${env.translationLayerFiles} file(s)` : "not installed"}</span>
    </div>
    <p class="hint">libhoudini / libndk are proprietary and optional. Install one from a verified official ZIP or HTTPS URL with its SHA-256. Local ZIPs take priority; the installer extracts only known files and never uploads anything.</p>
    <div class="form-grid">
      <label class="field wide"><span>Official ZIP (optional)</span>
        <div class="file-row">
          <button class="ghost small" id="btn-pick-translation-zip">Choose ZIP…</button>
          <span class="mono muted" id="translation-zip-path">${esc(state.translationZipPath ?? "No local archive selected")}</span>
        </div>
      </label>
      <label class="field wide"><span>Download URL (optional, HTTPS)</span><input id="translation-url" type="text" placeholder="https://…/official-system-image.zip" /></label>
      <label class="field wide"><span>SHA-256 of the archive (required)</span><input id="translation-sha" type="text" spellcheck="false" placeholder="64 hexadecimal characters" /></label>
    </div>
    <label class="check"><input id="translation-license" type="checkbox" /> <span>I accept the provider license for libhoudini/libndk.</span></label>
    <div class="actions">
      <button class="primary small" id="btn-install-translation">Install translation layer</button>
      <span class="hint">Current selection: <code>${esc(cfg.translationLayer === "none" ? "none — choose a layer above and save" : cfg.translationLayer)}</code></span>
    </div>
  </section>

  <section class="card">
    <div class="card-head">
      <h2>Prebuilt system images</h2>
      <span class="pill ${env.systemImagePresent ? "running" : "stopped"}"><i></i>${env.systemImagePresent ? "images installed" : "no images"}</span>
    </div>
    <p class="hint">EasyDroid does not compile LineageOS. Install a prebuilt x86_64 image ZIP (<code>system.img</code> plus optional <code>vendor.img</code>, <code>userdata.img</code>, kernel) from a verified official build. The archive's SHA-256 is mandatory; only known image files are extracted into the images directory.</p>
    <div class="form-grid">
      <label class="field wide"><span>Image ZIP (optional)</span>
        <div class="file-row">
          <button class="ghost small" id="btn-pick-images-zip">Choose ZIP…</button>
          <span class="mono muted" id="images-zip-path">${esc(state.imagesZipPath ?? "No local archive selected")}</span>
        </div>
      </label>
      <label class="field wide"><span>Download URL (optional, HTTPS)</span><input id="images-url" type="text" placeholder="https://…/lineage-easydroid-x86_64.zip" /></label>
      <label class="field wide"><span>SHA-256 of the archive (required)</span><input id="images-sha" type="text" spellcheck="false" placeholder="64 hexadecimal characters" /></label>
    </div>
    <label class="check"><input id="images-license" type="checkbox" /> <span>I accept the LineageOS/AOSP license terms for these images.</span></label>
    <div class="actions">
      <button class="primary small" id="btn-install-images">Install system images</button>
      <span class="hint">Target directory: <code>${esc(state.info!.dirs.images)}</code></span>
    </div>
  </section>`;
}

function updateLogView(): void {
  const pre = byId<HTMLPreElement>("log-view");
  if (pre) {
    pre.textContent = state.log
      ? state.log.content || "(log is empty)"
      : "No log file yet. Start the emulator to create one.";
    pre.scrollTop = pre.scrollHeight;
  }
  const meta = byId("log-meta");
  if (meta) {
    meta.textContent = state.log
      ? `${state.log.path} · ${state.log.lineCount} lines${state.log.truncated ? " · truncated" : ""}`
      : "";
  }
}

async function refreshLog(): Promise<void> {
  try {
    state.log = await api.tailLog(state.logKind, 400);
  } catch {
    state.log = null;
  }
  updateLogView();
}

async function loadInfo(): Promise<void> {
  state.info = await api.appInfo();
}

function attachCommon(): void {
  root.querySelectorAll<HTMLElement>("[data-tab]").forEach((element) => {
    element.addEventListener("click", () => {
      const tab = element.dataset.tab as Tab | undefined;
      if (!tab || tab === state.tab) return;
      state.tab = tab;
      render();
    });
  });
  root.querySelectorAll<HTMLElement>("[data-open-path]").forEach((element) => {
    element.addEventListener("click", () => {
      const path = element.dataset.openPath;
      if (!path) return;
      void api.openPath(path).catch((error) => notify(errorText(error), "error"));
    });
  });
}

function attachDashboard(): void {
  on("btn-start", "click", async () => {
    if (state.busy) return;
    state.busy = true;
    render();
    try {
      const result = await api.startEmulator();
      state.lastCommand = result.command;
      state.log = null;
      await loadInfo();
      notify(`Emulator started (pid ${result.pid})`);
    } catch (error) {
      notify(errorText(error), "error");
    } finally {
      state.busy = false;
      render();
    }
  });

  on("btn-stop", "click", async () => {
    if (state.busy) return;
    state.busy = true;
    render();
    try {
      await api.stopEmulator();
      await loadInfo();
      notify("Emulator stopped");
    } catch (error) {
      notify(errorText(error), "error");
    } finally {
      state.busy = false;
      render();
    }
  });

  on("btn-refresh", "click", async () => {
    try {
      await loadInfo();
      notify("Status refreshed");
    } catch (error) {
      notify(errorText(error), "error");
    }
    render();
  });

  on("btn-refresh-env", "click", async () => {
    try {
      state.info = await api.refreshEnvironment();
      notify("Environment probed");
    } catch (error) {
      notify(errorText(error), "error");
    }
    render();
  });

  root.querySelectorAll<HTMLElement>("[data-log]").forEach((element) => {
    element.addEventListener("click", () => {
      const kind = element.dataset.log;
      if (kind !== "qemu" && kind !== "serial") return;
      state.logKind = kind;
      state.log = null;
      render();
    });
  });

  on("btn-log-refresh", "click", () => {
    void refreshLog();
  });

  on("btn-open-logs", "click", () => {
    const dir = state.info?.dirs.logs;
    if (dir) void api.openPath(dir).catch((error) => notify(errorText(error), "error"));
  });

  void refreshLog();
}

function attachPlugins(): void {
  on("btn-install-plugin", "click", async () => {
    const selected = await open({
      directory: true,
      multiple: false,
      title: "Select a plugin folder",
    });
    if (typeof selected !== "string") return;
    try {
      state.info!.plugins = await api.installPlugin(selected, false);
      notify("Plugin installed");
    } catch (error) {
      const text = errorText(error);
      if (text.toLowerCase().includes("already installed")) {
        const replace = await confirm(
          "A plugin with this id is already installed. Replace it with the selected folder?",
          { title: "Replace plugin", kind: "warning" },
        );
        if (!replace) return;
        try {
          state.info!.plugins = await api.installPlugin(selected, true);
          notify("Plugin replaced");
        } catch (second) {
          notify(errorText(second), "error");
          return;
        }
      } else {
        notify(text, "error");
        return;
      }
    }
    render();
  });

  on("btn-open-plugins", "click", () => {
    const dir = state.info?.dirs.plugins;
    if (dir) void api.openPath(dir).catch((error) => notify(errorText(error), "error"));
  });

  on("btn-clear-console", "click", () => {
    state.pluginConsole = [];
    render();
  });

  root.querySelectorAll<HTMLInputElement>("[data-toggle]").forEach((element) => {
    element.addEventListener("change", async () => {
      const id = element.dataset.toggle;
      if (!id) return;
      try {
        state.info!.plugins = await api.setPluginEnabled(id, element.checked);
        notify(element.checked ? "Plugin enabled" : "Plugin disabled");
      } catch (error) {
        notify(errorText(error), "error");
      }
      render();
    });
  });

  root.querySelectorAll<HTMLElement>("[data-run]").forEach((element) => {
    element.addEventListener("click", async () => {
      const id = element.dataset.run;
      if (!id || state.busy) return;
      state.activePlugins.get(id)?.deactivate();
      state.activePlugins.delete(id);
      state.busy = true;
      render();
      try {
        const handle = await launchPlugin(id, {
          log: (line) => state.pluginConsole.push(line),
          notify,
        });
        state.activePlugins.set(id, handle);
        state.pluginConsole.push(`[runtime] ${id} is active; use api.invoke() for host calls`);
      } catch (error) {
        state.pluginConsole.push(`[runtime] ${id} failed: ${errorText(error)}`);
        notify(errorText(error), "error");
      } finally {
        state.busy = false;
        render();
      }
    });
  });

  const consoleElement = byId<HTMLPreElement>("plugin-console");
  if (consoleElement) {
    consoleElement.textContent =
      state.pluginConsole.join("\n") ||
      "Plugin output appears here. Run a plugin to load its entry module.";
    consoleElement.scrollTop = consoleElement.scrollHeight;
  }
}

function attachReports(): void {
  on("btn-pick-log", "click", async () => {
    const selected = await open({
      multiple: false,
      title: "Choose a logcat or tombstone file",
      filters: [{ name: "Logs", extensions: ["log", "txt", "tombstone"] }],
    });
    if (typeof selected === "string") {
      state.selectedLogPath = selected;
      render();
    }
  });

  on("btn-open-reports", "click", () => {
    const dir = state.info?.dirs.reports;
    if (dir) void api.openPath(dir).catch((error) => notify(errorText(error), "error"));
  });

  on("btn-analyze", "click", async () => {
    if (state.reportBusy) return;
    const input = byId<HTMLTextAreaElement>("log-input");
    state.logDraft = input?.value ?? state.logDraft;
    if (!state.logDraft.trim() && !state.selectedLogPath) {
      notify("Paste a log or choose a file first.", "warn");
      return;
    }
    state.reportBusy = true;
    render();
    try {
      const text = state.logDraft.trim() ? state.logDraft : null;
      const path = text ? null : state.selectedLogPath;
      state.report = await api.analyzeReport(text, path);
      notify("Report generated");
    } catch (error) {
      notify(errorText(error), "error");
    } finally {
      state.reportBusy = false;
      render();
    }
  });

  on("btn-open-report", "click", () => {
    const dir = state.report?.jsonPath;
    if (!dir) return;
    void api.openPath(dir).catch((error) => notify(errorText(error), "error"));
  });

  on("btn-copy-report", "click", () => {
    if (!state.report) return;
    void navigator.clipboard
      .writeText(state.report.markdown)
      .then(() => notify("Markdown copied"))
      .catch((error) => notify(errorText(error), "error"));
  });
}

function attachSettings(): void {
  on("btn-settings-reset", "click", () => render());

  on("btn-pick-translation-zip", "click", async () => {
    const selected = await open({
      multiple: false,
      title: "Choose an official translation-layer ZIP",
      filters: [{ name: "ZIP archives", extensions: ["zip"] }],
    });
    if (typeof selected === "string") {
      state.translationZipPath = selected;
      render();
    }
  });

  on("btn-install-translation", "click", async () => {
    if (state.translationBusy) return;
    const config = state.info!.config;
    if (config.translationLayer === "none") {
      notify("Select libhoudini or libndk above and save Settings first.", "warn");
      return;
    }
    const url = byId<HTMLInputElement>("translation-url")?.value.trim() ?? "";
    const sha256 = byId<HTMLInputElement>("translation-sha")?.value.trim() ?? "";
    const accepted = byId<HTMLInputElement>("translation-license")?.checked ?? false;
    if (!accepted) {
      notify("Accept the provider license before installing.", "warn");
      return;
    }
    if (!state.translationZipPath && !url) {
      notify("Choose an official ZIP or provide an HTTPS URL.", "warn");
      return;
    }
    if (!/^[0-9a-fA-F]{64}$/.test(sha256)) {
      notify("Paste the archive's 64-character SHA-256.", "warn");
      return;
    }

    state.translationBusy = true;
    const button = byId<HTMLButtonElement>("btn-install-translation");
    if (button) {
      button.disabled = true;
      button.textContent = "Installing…";
    }
    try {
      const result = await api.installTranslationLayer({
        kind: config.translationLayer,
        archivePath: state.translationZipPath,
        url: url || null,
        sha256,
        acceptLicense: true,
      });
      state.translationZipPath = null;
      state.info = await api.appInfo();
      notify(`Installed ${result.kind} (${result.files.length} file(s))`);
    } catch (error) {
      notify(errorText(error), "error");
    } finally {
      state.translationBusy = false;
      render();
    }
  });

  on("btn-pick-images-zip", "click", async () => {
    const selected = await open({
      multiple: false,
      title: "Choose a prebuilt LineageOS image ZIP",
      filters: [{ name: "ZIP archives", extensions: ["zip"] }],
    });
    if (typeof selected === "string") {
      state.imagesZipPath = selected;
      render();
    }
  });

  on("btn-install-images", "click", async () => {
    if (state.imagesBusy) return;
    const url = byId<HTMLInputElement>("images-url")?.value.trim() ?? "";
    const sha256 = byId<HTMLInputElement>("images-sha")?.value.trim() ?? "";
    const accepted = byId<HTMLInputElement>("images-license")?.checked ?? false;
    if (!accepted) {
      notify("Accept the LineageOS/AOSP license terms before installing.", "warn");
      return;
    }
    if (!state.imagesZipPath && !url) {
      notify("Choose a prebuilt image ZIP or provide an HTTPS URL.", "warn");
      return;
    }
    if (!/^[0-9a-fA-F]{64}$/.test(sha256)) {
      notify("Paste the archive's 64-character SHA-256.", "warn");
      return;
    }

    state.imagesBusy = true;
    const button = byId<HTMLButtonElement>("btn-install-images");
    if (button) {
      button.disabled = true;
      button.textContent = "Installing…";
    }
    try {
      const result = await api.installSystemImages({
        archivePath: state.imagesZipPath,
        url: url || null,
        sha256,
        acceptLicense: true,
      });
      state.imagesZipPath = null;
      state.info = await api.appInfo();
      notify(`Installed ${result.images.length} image file(s) into ${result.directory}`);
    } catch (error) {
      notify(errorText(error), "error");
    } finally {
      state.imagesBusy = false;
      render();
    }
  });

  on("btn-save-settings", "click", async () => {
    const cfg = state.info!.config;
    const value = (id: string): string =>
      byId<HTMLInputElement | HTMLSelectElement | HTMLTextAreaElement>(id)?.value.trim() ?? "";
    const number = (id: string, fallback: number): number => {
      const parsed = Number.parseInt(value(id), 10);
      return Number.isFinite(parsed) ? parsed : fallback;
    };
    const optional = (id: string): string | null => value(id) || null;
    const extra = byId<HTMLTextAreaElement>("set-extra")?.value ?? "";

    const config: AppConfig = {
      ramMb: number("set-ram", cfg.ramMb),
      cpuCores: number("set-cores", cfg.cpuCores),
      adbPort: number("set-adb", cfg.adbPort),
      resolution: {
        width: number("set-width", cfg.resolution.width),
        height: number("set-height", cfg.resolution.height),
        dpi: number("set-dpi", cfg.resolution.dpi),
      },
      renderer: (value("set-renderer") || cfg.renderer) as AppConfig["renderer"],
      accel: (value("set-accel") || cfg.accel) as AppConfig["accel"],
      translationLayer: (value("set-translation") || cfg.translationLayer) as AppConfig["translationLayer"],
      headless: byId<HTMLInputElement>("set-headless")?.checked ?? false,
      qemuPath: optional("set-qemu"),
      imageDir: optional("set-images"),
      extraQemuArgs: extra
        .split(/\r?\n/)
        .map((line) => line.trim())
        .filter((line) => line.length > 0),
    };

    try {
      state.info!.config = await api.saveConfig(config);
      state.info = await api.appInfo();
      notify("Settings saved");
      render();
    } catch (error) {
      notify(errorText(error), "error");
    }
  });
}

function render(): void {
  if (!isTauri()) {
    root.className = "boot";
    root.innerHTML = `
      <div class="center-panel">
        <div class="brand-mark large">E</div>
        <h1>EasyDroid</h1>
        <p class="muted">This page must run inside the EasyDroid desktop app.</p>
        <p class="hint">Start it with <code>pnpm --dir apps/desktop tauri dev</code>.</p>
      </div>`;
    return;
  }

  if (state.bootError) {
    root.className = "boot";
    root.innerHTML = `
      <div class="center-panel">
        <div class="brand-mark large">E</div>
        <h1>EasyDroid could not start</h1>
        <p class="muted">${esc(state.bootError)}</p>
        <button class="primary" id="btn-retry">Retry</button>
      </div>`;
    on("btn-retry", "click", () => {
      state.bootError = "";
      void boot();
    });
    return;
  }

  if (!state.info) {
    root.className = "boot";
    root.innerHTML = `<div class="center-panel"><div class="spinner"></div><p class="muted">Connecting to EasyDroid…</p></div>`;
    return;
  }

  root.className = "";
  const pages: Record<Tab, () => string> = {
    dashboard: dashboardPage,
    plugins: pluginsPage,
    reports: reportsPage,
    settings: settingsPage,
  };
  root.innerHTML = shell(pages[state.tab]());
  attachCommon();

  switch (state.tab) {
    case "dashboard":
      attachDashboard();
      break;
    case "plugins":
      attachPlugins();
      break;
    case "reports":
      attachReports();
      break;
    case "settings":
      attachSettings();
      break;
  }
}

async function poll(): Promise<void> {
  if (!state.info || state.tab !== "dashboard" || state.busy) return;
  try {
    const status = await api.emulatorStatus();
    const previous = state.info.emulator;
    if (previous.running !== status.running || previous.pid !== status.pid) {
      state.info.emulator = status;
      render();
    }
  } catch {
    // Polling is best effort; the manual Refresh button reports errors.
  }
}

function startPolling(): void {
  if (state.polling) window.clearInterval(state.polling);
  state.polling = window.setInterval(() => void poll(), 3000);
}

async function boot(): Promise<void> {
  if (!isTauri()) {
    render();
    return;
  }
  try {
    await loadInfo();
  } catch (error) {
    state.bootError = errorText(error);
  }
  render();
  if (state.info) startPolling();
}

void boot();
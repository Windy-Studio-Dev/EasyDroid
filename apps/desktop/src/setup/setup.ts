// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 EasyDroid contributors

/**
 * Standalone MuMu-style first-run installer.
 *
 * Real data sources:
 *  - api.appInfo()             -> crosvm runtime, system images, WHPX library
 *  - api.checkVirtualization() -> CPU virtualization / WHPX usability
 *  - api.dataLocation()        -> install directory + free space
 *  - api.relocateDataDir()     -> custom install location (copies + switches)
 *  - api.bootstrap()           -> downloads/prepares emulator, images, ARM layer
 *  - "install-progress" event  -> component / stage / percent from the installer
 *
 * The current Rust installer only reports a coarse percentage; it has no
 * byte counts, speed, pause or cancel capability. The UI says so explicitly
 * instead of faking those values.
 */
import "./setup.css";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { open } from "@tauri-apps/plugin-dialog";
import { api, errorText, isTauri, type DataLocation } from "../api";
import { icon } from "../icons";
import {
  applyStyle,
  applyTheme,
  loadPrefs,
  savePrefs,
  type StylePref,
  type Theme,
} from "../prefs";
import type { AppInfo, VirtualizationStatus } from "../types";

type Stage = "preparing" | "install" | "progress" | "done" | "error";
type CheckState = "checking" | "ok" | "warn" | "fail";
type Modal = "" | "eula" | "about";

interface SetupCheck {
  key: string;
  title: string;
  detail: string;
  state: CheckState;
}

interface InstallProgress {
  component: string;
  stage: string;
  percent: number;
}

interface SavedSetup {
  accepted: boolean;
  useCustomPath: boolean;
  customPath: string;
}

const SETUP_KEY = "easydroid.setup";
const EULA_URL =
  "https://github.com/Windy-Xiaofei/EasyDroid/blob/main/docs/licenses.md";
const GPL_URL = "https://www.gnu.org/licenses/gpl-3.0.html";
const AOSP_URL = "https://source.android.com/docs/setup/about/licenses";
const ISSUES_URL = "https://github.com/Windy-Xiaofei/EasyDroid/issues/new";
const REPO_URL = "https://github.com/Windy-Xiaofei/EasyDroid";

const prefs = loadPrefs();
applyTheme(prefs.theme);
applyStyle(prefs.style);

// QA-only preview: ?style=liquid&theme=dark overrides the appearance for this
// load without touching the saved preference.
{
  const query = new URLSearchParams(window.location.search);
  const qStyle = query.get("style");
  const qTheme = query.get("theme");
  if (
    qStyle === "auto" ||
    qStyle === "material" ||
    qStyle === "fluent" ||
    qStyle === "liquid"
  ) {
    prefs.style = qStyle;
    applyStyle(prefs.style);
  }
  if (qTheme === "light" || qTheme === "dark" || qTheme === "system") {
    prefs.theme = qTheme;
    applyTheme(prefs.theme);
  }
}

const root = document.querySelector<HTMLDivElement>("#setup-root");
if (!root) throw new Error("missing #setup-root");

const tauri = isTauri();

const setupPrefs = loadSetupPrefs();

const state = {
  stage: "preparing" as Stage,
  checks: initialChecks() as SetupCheck[],
  info: null as AppInfo | null,
  virt: null as VirtualizationStatus | null,
  data: null as DataLocation | null,
  accepted: setupPrefs.accepted,
  useCustomPath: setupPrefs.useCustomPath,
  customPath: setupPrefs.customPath,
  busy: false,
  progress: { component: "", stage: "preparing", percent: 0 } as InstallProgress,
  installed: [] as string[],
  error: "",
  modal: "" as Modal,
  banner: "",
  bannerKind: "" as "" | "ok" | "error",
  updateBusy: false,
};

let loadSeq = 0;

function esc(value: unknown): string {
  return String(value)
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;");
}

function loadSetupPrefs(): SavedSetup {
  try {
    const raw = localStorage.getItem(SETUP_KEY);
    if (raw) {
      const parsed = JSON.parse(raw) as Partial<SavedSetup>;
      return {
        accepted: parsed.accepted === true,
        useCustomPath: parsed.useCustomPath === true,
        customPath: typeof parsed.customPath === "string" ? parsed.customPath : "",
      };
    }
  } catch {
    /* malformed setup prefs are ignored */
  }
  return { accepted: false, useCustomPath: false, customPath: "" };
}

function persistSetup(): void {
  try {
    localStorage.setItem(
      SETUP_KEY,
      JSON.stringify({
        accepted: state.accepted,
        useCustomPath: state.useCustomPath,
        customPath: state.customPath,
      }),
    );
  } catch {
    /* private mode: the choice still works for this session */
  }
}

function initialChecks(): SetupCheck[] {
  return [
    { key: "virt", title: "虚拟化 · WHPX", detail: "正在检测…", state: "checking" },
    { key: "runtime", title: "crosvm 运行时", detail: "正在检测…", state: "checking" },
    { key: "images", title: "系统镜像", detail: "正在检测…", state: "checking" },
  ];
}

function displayPath(): string {
  if (state.useCustomPath && state.customPath.trim()) return state.customPath.trim();
  return state.data?.root ?? "";
}

function freeSpaceText(): string {
  if (!state.data || state.data.freeMb == null) return "";
  const gb = state.data.freeMb / 1024;
  return gb >= 10 ? `${gb.toFixed(1)} GB 可用` : `${state.data.freeMb} MB 可用`;
}

function delay(ms: number): Promise<void> {
  return new Promise((resolve) => window.setTimeout(resolve, ms));
}

/* ------------------------------ Environment ----------------------------- */

function buildChecks(
  info: AppInfo | null,
  virt: VirtualizationStatus | null,
  virtError: string,
): SetupCheck[] {
  const env = info?.environment;
  const runtimeOk = Boolean(env?.qemuPresent);
  const imagesOk = Boolean(env?.systemImagePresent);
  const virtOk = Boolean(virt?.ready);

  let virtDetail = "已就绪";
  if (!virt) virtDetail = virtError || "检测失败";
  else if (!virtOk) virtDetail = virt.problems[0] ?? "未启用硬件虚拟化";

  return [
    {
      key: "virt",
      title: "虚拟化 · WHPX",
      detail: virtDetail,
      state: virt ? (virtOk ? "ok" : "warn") : "warn",
    },
    {
      key: "runtime",
      title: "crosvm 运行时",
      detail: runtimeOk ? env?.qemuVersion ?? "已找到" : "未找到（安装时尝试补齐）",
      state: runtimeOk ? "ok" : "warn",
    },
    {
      key: "images",
      title: "系统镜像",
      detail: imagesOk ? "已就绪" : "未安装（安装时自动下载）",
      state: imagesOk ? "ok" : "warn",
    },
  ];
}

async function loadEnvironment(preparing: boolean): Promise<void> {
  const seq = ++loadSeq;
  if (preparing) {
    state.stage = "preparing";
    state.error = "";
  }
  state.checks = initialChecks();
  render();

  if (!tauri) {
    // Browser preview: what is shown is explicitly a preview, never a fake
    // "ready" state and never a fake progress bar.
    state.checks = [
      { key: "virt", title: "虚拟化 · WHPX", detail: "网页预览：未连接桌面端", state: "warn" },
      { key: "runtime", title: "crosvm 运行时", detail: "网页预览：未连接桌面端", state: "warn" },
      { key: "images", title: "系统镜像", detail: "网页预览：未连接桌面端", state: "warn" },
    ];
    await delay(350);
    if (seq !== loadSeq) return;
    state.stage = "install";
    state.banner = "当前是网页预览：请在 EasyDroid 桌面应用中打开安装向导以读取环境并安装。";
    state.bannerKind = "error";
    render();
    return;
  }

  try {
    const [info, virtResult, data] = await Promise.all([
      api.appInfo(),
      api
        .checkVirtualization()
        .then((value) => ({ value, error: "" }))
        .catch((error: unknown) => ({ value: null, error: errorText(error) })),
      api.dataLocation().catch(() => null),
    ]);
    if (seq !== loadSeq) return;
    state.info = info;
    state.virt = virtResult.value;
    state.data = data;
    if (!state.customPath && data?.defaultRoot) state.customPath = data.defaultRoot;
    state.checks = buildChecks(info, virtResult.value, virtResult.error);
    if (state.stage === "preparing") {
      await delay(650);
      if (seq !== loadSeq) return;
      state.stage = "install";
    }
  } catch (error) {
    if (seq !== loadSeq) return;
    state.error = errorText(error);
    state.checks = initialChecks().map((check) => ({
      ...check,
      detail: "检测失败",
      state: "warn",
    }));
  }
  render();
}

/* ------------------------------- Installing ------------------------------ */

const COMPONENT_LABEL: Record<string, string> = {
  emulator: "Android 运行时",
  system_images: "系统镜像",
  houdini: "ARM 兼容层",
  libndk: "ARM 兼容层",
  location: "安装位置",
};

const PHASE_LABEL: Record<string, string> = {
  preparing: "正在准备",
  downloading: "正在下载",
  verifying: "正在校验镜像",
  installing: "正在安装",
  done: "已完成",
};

function progressLabel(): string {
  const comp = COMPONENT_LABEL[state.progress.component] ?? state.progress.component;
  const phase = PHASE_LABEL[state.progress.stage] ?? state.progress.stage;
  if (!comp) return state.progress.stage === "preparing" ? "正在准备安装…" : "正在安装…";
  return `${phase} ${comp}`;
}

function samePath(a: string, b: string): boolean {
  return a.trim().replace(/[\\/]+$/, "").toLowerCase() === b.trim().replace(/[\\/]+$/, "").toLowerCase();
}

async function beginInstall(): Promise<void> {
  if (!state.accepted || state.busy) return;
  if (!tauri) {
    state.banner = "请在 EasyDroid 桌面应用中运行安装向导。";
    state.bannerKind = "error";
    state.stage = "install";
    render();
    return;
  }

  state.stage = "progress";
  state.busy = true;
  state.error = "";
  state.installed = [];
  state.progress = { component: "", stage: "preparing", percent: 0 };
  state.banner = "";
  persistSetup();
  render();

  let unlisten: UnlistenFn | undefined;
  try {
    unlisten = await listen<InstallProgress>("install-progress", (event) => {
      const payload = event.payload;
      if (!payload) return;
      state.progress = {
        component: String(payload.component ?? ""),
        stage: String(payload.stage ?? ""),
        percent: Math.max(0, Math.min(100, Number(payload.percent) || 0)),
      };
      if (state.stage === "progress") render();
    });

    // Custom install location: the backend copies the data directory and
    // switches to it before the installer resolves any component.
    if (
      state.useCustomPath &&
      state.customPath.trim() &&
      (!state.data || !samePath(state.customPath, state.data.root))
    ) {
      state.progress = { component: "location", stage: "preparing", percent: 0 };
      render();
      state.data = await api.relocateDataDir(state.customPath.trim());
      persistSetup();
    }

    const result = await api.bootstrap();
    state.installed = result.installed ?? [];
    state.progress = { component: "", stage: "done", percent: 100 };
    state.stage = "done";
    state.busy = false;
    // Refresh real status for the completion summary (best effort only).
    state.info = await api.appInfo().catch(() => state.info);
    state.data = await api.dataLocation().catch(() => state.data);
    render();
  } catch (error) {
    state.busy = false;
    state.error = errorText(error);
    state.stage = "error";
    render();
  } finally {
    unlisten?.();
  }
}

/* -------------------------------- Actions -------------------------------- */

async function openExternal(url: string): Promise<void> {
  if (tauri) {
    try {
      await api.openUrl(url);
    } catch {
      window.open(url, "_blank", "noopener,noreferrer");
    }
  } else {
    window.open(url, "_blank", "noopener,noreferrer");
  }
}

async function choosePath(): Promise<void> {
  if (!tauri) return;
  try {
    const selected = await open({
      directory: true,
      multiple: false,
      title: "选择 EasyDroid 安装位置",
    });
    if (typeof selected === "string" && selected.trim()) {
      state.customPath = selected;
      state.useCustomPath = true;
      persistSetup();
      render();
    }
  } catch (error) {
    state.banner = errorText(error);
    state.bannerKind = "error";
    render();
  }
}

async function checkUpdate(): Promise<void> {
  if (!tauri) {
    state.banner = "网页预览无法检查更新。";
    state.bannerKind = "error";
    render();
    return;
  }
  state.updateBusy = true;
  state.banner = "";
  render();
  try {
    const info = await api.checkForUpdate();
    if (info?.available) {
      state.banner = `发现新版本 ${info.latestVersion}（当前 ${info.currentVersion}），可在主界面下载。`;
    } else {
      state.banner = `已是最新版本（v${state.info?.appVersion ?? "—"}）。`;
    }
    state.bannerKind = info?.available ? "ok" : "ok";
  } catch (error) {
    state.banner = `检查更新失败：${errorText(error)}`;
    state.bannerKind = "error";
  }
  state.updateBusy = false;
  render();
}

async function enterMain(): Promise<void> {
  window.location.assign("index.html");
}

async function launchEmulator(): Promise<void> {
  if (!tauri || state.busy) return;
  state.busy = true;
  state.banner = "";
  render();
  try {
    await api.startEmulator();
    state.banner = "模拟器已启动，正在打开 EasyDroid 主界面…";
    state.bannerKind = "ok";
    render();
    window.setTimeout(() => void enterMain(), 700);
  } catch (error) {
    state.banner = `启动失败：${errorText(error)}`;
    state.bannerKind = "error";
  }
  state.busy = false;
  render();
}

/* ------------------------------- Rendering ------------------------------- */

function checkList(checks: SetupCheck[], compact = false): string {
  return `<ul class="setup-checks ${compact ? "is-compact" : ""}">${checks
    .map((check) => {
      const mark =
        check.state === "checking"
          ? `<span class="check-spinner" aria-hidden="true"></span>`
          : check.state === "ok"
            ? `<span class="check-mark is-ok">${icon("check", 12)}</span>`
            : `<span class="check-mark is-warn">!</span>`;
      return `<li class="setup-check is-${check.state}">
        ${mark}
        <span class="check-text">
          <span class="check-title">${esc(check.title)}</span>
          ${compact ? "" : `<span class="check-detail">${esc(check.detail)}</span>`}
        </span>
      </li>`;
    })
    .join("")}</ul>`;
}

function nonOkChecks(): SetupCheck[] {
  return state.checks.filter((check) => check.state !== "ok");
}

function brandBlock(): string {
  const version = state.info?.appVersion;
  return `
    <div class="brand-block">
      <div class="brand-tile" aria-hidden="true"><span class="brand-glyph">E</span></div>
      <div class="brand-name">EasyDroid <span class="brand-suffix">模拟器</span></div>
      ${version ? `<span class="brand-version">v${esc(version)}</span>` : ""}
    </div>`;
}

function previewBanner(): string {
  if (!state.banner) return "";
  return `<div class="setup-banner is-${state.bannerKind || "ok"}" role="status">${esc(
    state.banner,
  )}</div>`;
}

function topBar(): string {
  return `
    <header class="setup-topbar">
      <div class="setup-topbar-title">EasyDroid <span>安装向导</span></div>
      <div class="setup-topbar-actions">
        <label class="style-select-wrap" title="界面风格">
          <span class="sr-only">界面风格</span>
          <select id="setup-style" class="style-select" aria-label="界面风格">
            <option value="auto"${prefs.style === "auto" ? " selected" : ""}>自动风格</option>
            <option value="material"${prefs.style === "material" ? " selected" : ""}>Material</option>
            <option value="fluent"${prefs.style === "fluent" ? " selected" : ""}>Fluent</option>
            <option value="liquid"${prefs.style === "liquid" ? " selected" : ""}>Liquid Glass</option>
          </select>
        </label>
        <button class="topbar-link" data-action="theme" title="切换浅色 / 深色 / 跟随系统">
          ${prefs.theme === "dark" ? "深色" : prefs.theme === "light" ? "浅色" : "跟随系统"}
        </button>
        <button class="topbar-link" data-action="check-update" ${state.updateBusy ? "disabled" : ""}>
          ${state.updateBusy ? "检查中…" : "检查更新"}
        </button>
        <button class="topbar-link" data-action="about">关于</button>
      </div>
    </header>`;
}

function preparingView(): string {
  return `
    <section class="setup-card stage-preparing" aria-live="polite">
      ${brandBlock()}
      <div class="setup-progress is-indeterminate" role="progressbar" aria-label="正在准备安装环境">
        <div class="progress-fill"></div>
      </div>
      <p class="setup-status">正在准备安装环境，请稍候…</p>
      ${checkList(state.checks)}
      ${
        state.error
          ? `<div class="setup-error-box">
               <p>${esc(state.error)}</p>
               <button class="btn ghost small" data-action="retry-env">重新检测</button>
             </div>`
          : ""
      }
      ${previewBanner()}
    </section>
    <footer class="setup-footer">
      <button class="link-btn" data-action="contact">联系客服 <span aria-hidden="true">›</span></button>
    </footer>`;
}

function installView(): string {
  const ready = state.checks.every((check) => check.state === "ok");
  const warnings = nonOkChecks();
  const path = displayPath();
  const space = freeSpaceText();
  return `
    <section class="setup-card stage-install">
      ${brandBlock()}
      <p class="setup-tagline">轻量、流畅的 Android 模拟器</p>
      ${previewBanner()}
      ${
        warnings.length
          ? `<div class="setup-notice">
               <div class="notice-head">
                 <span class="notice-dot"></span>
                 <span>${ready ? "环境已就绪" : `安装前有 ${warnings.length} 项需要留意`}</span>
                 <button class="link-btn tiny" data-action="retry-env">重新检测</button>
               </div>
               ${checkList(state.checks, true)}
             </div>`
          : `<div class="setup-ready-line"><span class="notice-dot is-ok"></span>环境已就绪，可以直接安装</div>`
      }
      <button class="btn primary install-btn" data-action="install" ${state.accepted && tauri ? "" : "disabled"}>
        立即安装
      </button>
      ${
        state.useCustomPath
          ? `<div class="path-panel">
               <label class="path-label" for="custom-path">安装位置</label>
               <div class="path-row">
                 <input id="custom-path" class="path-input" type="text" spellcheck="false"
                        value="${esc(state.customPath)}" placeholder="例如 D:\\EasyDroid" />
                 <button class="btn ghost small" data-action="browse">${icon("folder", 14)} 浏览</button>
               </div>
               <div class="path-meta">
                 <span>${state.customPath.trim() ? esc(state.customPath.trim()) : "使用默认位置"}</span>
                 ${space ? `<span>${esc(space)}</span>` : ""}
               </div>
             </div>`
          : `<button class="path-summary" data-action="custom">安装位置：${esc(path || "默认位置")} <span>›</span></button>`
      }
      <div class="setup-bottom">
        <div class="eula-row">
          <input id="eula-check" type="checkbox" ${state.accepted ? "checked" : ""} />
          <label for="eula-check">我已阅读并同意</label>
          <button class="link-btn inline" data-action="eula">《用户协议与隐私政策》</button>
        </div>
        <button class="link-btn" data-action="custom">${state.useCustomPath ? "收起自定义安装" : "自定义安装"} <span aria-hidden="true">›</span></button>
      </div>
      ${!tauri ? `<p class="setup-footnote">网页预览不会执行安装；请在桌面端打开本页。</p>` : ""}
    </section>
    <footer class="setup-footer">
      <button class="link-btn" data-action="contact">联系客服 <span aria-hidden="true">›</span></button>
    </footer>`;
}

function progressView(): string {
  const percent = Math.max(0, Math.min(100, state.progress.percent));
  return `
    <section class="setup-card stage-progress" aria-live="polite">
      ${brandBlock()}
      <div class="setup-progress" role="progressbar" aria-valuemin="0" aria-valuemax="100"
           aria-valuenow="${percent}" aria-label="安装进度">
        <div class="progress-fill" style="width: ${percent}%"></div>
      </div>
      <div class="progress-row">
        <span class="progress-text">${esc(progressLabel())}</span>
        <span class="progress-percent">${percent}%</span>
      </div>
      <p class="progress-note">进度由 EasyDroid 安装器实时上报。当前安装器内核只提供百分比与阶段，不提供字节数、网速、暂停或取消。</p>
      <div class="progress-actions">
        <button class="btn ghost" disabled title="当前安装器内核不支持暂停">暂停</button>
        <button class="btn ghost" disabled title="当前安装器内核不支持取消安装">取消安装</button>
      </div>
    </section>
    <footer class="setup-footer">
      <button class="link-btn" data-action="contact">联系客服 <span aria-hidden="true">›</span></button>
    </footer>`;
}

function doneView(): string {
  const installed = state.installed.length
    ? `<ul class="installed-list">${state.installed
        .map((item) => `<li>${icon("check", 13)} ${esc(item)}</li>`)
        .join("")}</ul>`
    : `<p class="installed-empty">运行环境已就绪，无需额外下载。</p>`;
  return `
    <section class="setup-card stage-done">
      ${brandBlock()}
      <div class="done-badge" aria-hidden="true">${icon("check", 26)}</div>
      <h1 class="done-title">安装完成</h1>
      <p class="done-sub">EasyDroid 已准备就绪，可以进入主界面或直接启动模拟器。</p>
      ${installed}
      <p class="done-path">安装位置：${esc(displayPath() || "默认位置")}</p>
      ${previewBanner()}
      <div class="done-actions">
        <button class="btn primary" data-action="enter">进入 EasyDroid</button>
        <button class="btn ghost" data-action="launch" ${state.busy ? "disabled" : ""}>${icon("play", 14)} 启动模拟器</button>
      </div>
    </section>`;
}

function errorView(): string {
  return `
    <section class="setup-card stage-error">
      ${brandBlock()}
      <div class="error-badge" aria-hidden="true">!</div>
      <h1 class="done-title">安装未完成</h1>
      <p class="error-detail">${esc(state.error || "安装器返回了未知错误。")}</p>
      <p class="error-hint">请检查网络连接、磁盘空间与写入权限后重试；如果问题持续，请联系客服。</p>
      <div class="done-actions">
        <button class="btn primary" data-action="retry-install">重试安装</button>
        <button class="btn ghost" data-action="back-install">返回安装页</button>
      </div>
    </section>
    <footer class="setup-footer">
      <button class="link-btn" data-action="contact">联系客服 <span aria-hidden="true">›</span></button>
    </footer>`;
}

function modalView(): string {
  if (state.modal === "eula") {
    return `
      <div class="setup-modal-backdrop" data-action="close-modal">
        <div class="setup-modal" role="dialog" aria-modal="true" aria-label="用户协议与隐私政策">
          <div class="modal-head">
            <h2>用户协议与隐私政策</h2>
            <button class="icon-btn" data-action="close-modal" aria-label="关闭">${icon("close", 16)}</button>
          </div>
          <div class="modal-body">
            <p>EasyDroid 本身以 <strong>GPL-3.0-or-later</strong> 发布。安装与运行 Android 系统镜像时，你还需遵守 AOSP / LineageOS 及相关组件的许可条款。</p>
            <p>本安装向导只会在你主动点击安装后，使用系统安装器下载并准备运行环境；不会在后台收集你的个人数据。诊断日志仅保存在本机，除非你主动导出，否则不会上传。</p>
            <ul>
              <li><button class="link-btn inline" data-action="external" data-href="${EULA_URL}">EasyDroid 许可说明</button></li>
              <li><button class="link-btn inline" data-action="external" data-href="${AOSP_URL}">Android 开源项目许可</button></li>
              <li><button class="link-btn inline" data-action="external" data-href="${GPL_URL}">GNU GPL v3</button></li>
            </ul>
            <p class="modal-note">点击“我已阅读并同意”仅表示你接受上述条款，不会自动开始安装。</p>
          </div>
          <div class="modal-actions">
            <button class="btn primary" data-action="agree-eula">我已阅读并同意</button>
          </div>
        </div>
      </div>`;
  }
  if (state.modal === "about") {
    return `
      <div class="setup-modal-backdrop" data-action="close-modal">
        <div class="setup-modal" role="dialog" aria-modal="true" aria-label="关于 EasyDroid">
          <div class="modal-head">
            <h2>关于 EasyDroid</h2>
            <button class="icon-btn" data-action="close-modal" aria-label="关闭">${icon("close", 16)}</button>
          </div>
          <div class="modal-body">
            <p><strong>EasyDroid ${state.info?.appVersion ? `v${esc(state.info.appVersion)}` : ""}</strong> — 轻量、流畅的 Android 模拟器。</p>
            <p>安装向导负责检查运行环境、下载系统组件并准备首次启动；主界面负责日常的模拟器实例与配置管理。</p>
            <ul>
              <li>许可证：GPL-3.0-or-later（LOGO 与第一方图标 CC BY-SA 4.0）</li>
              <li>Android / LineageOS 镜像受其各自许可约束</li>
            </ul>
            <ul class="modal-links">
              <li><button class="link-btn inline" data-action="external" data-href="${REPO_URL}">GitHub 仓库</button></li>
              <li><button class="link-btn inline" data-action="external" data-href="${ISSUES_URL}">问题反馈 / 联系客服</button></li>
            </ul>
          </div>
          <div class="modal-actions">
            <button class="btn ghost" data-action="check-update">检查更新</button>
            <button class="btn primary" data-action="close-modal">关闭</button>
          </div>
        </div>
      </div>`;
  }
  return "";
}

function render(): void {
  const stage =
    state.stage === "preparing"
      ? preparingView()
      : state.stage === "progress"
        ? progressView()
        : state.stage === "done"
          ? doneView()
          : state.stage === "error"
            ? errorView()
            : installView();
  root!.innerHTML = `<div class="setup-shell">${topBar()}<main class="setup-main">${stage}</main></div>${modalView()}`;
}

/* -------------------------------- Events --------------------------------- */

root.addEventListener("click", (event) => {
  const target = (event.target as HTMLElement).closest<HTMLElement>("[data-action]");
  if (!target) return;
  const action = target.dataset.action;
  switch (action) {
    case "contact":
      void openExternal(ISSUES_URL);
      break;
    case "about":
      state.modal = "about";
      render();
      break;
    case "eula":
      state.modal = "eula";
      render();
      break;
    case "close-modal":
      if (event.target !== target && target.classList.contains("setup-modal-backdrop")) break;
      state.modal = "";
      render();
      break;
    case "agree-eula":
      state.accepted = true;
      persistSetup();
      state.modal = "";
      render();
      break;
    case "external":
      if (target.dataset.href) void openExternal(target.dataset.href);
      break;
    case "theme": {
      const next: Theme =
        prefs.theme === "system" ? "light" : prefs.theme === "light" ? "dark" : "system";
      prefs.theme = next;
      applyTheme(next);
      savePrefs(prefs);
      render();
      break;
    }
    case "check-update":
      void checkUpdate();
      break;
    case "retry-env":
      void loadEnvironment(state.stage === "preparing");
      break;
    case "install":
    case "retry-install":
      void beginInstall();
      break;
    case "back-install":
      state.stage = "install";
      state.error = "";
      state.banner = "";
      render();
      break;
    case "custom":
      state.useCustomPath = !state.useCustomPath;
      if (state.useCustomPath && !state.customPath.trim()) {
        state.customPath = state.data?.defaultRoot ?? "";
      }
      persistSetup();
      render();
      break;
    case "browse":
      void choosePath();
      break;
    case "enter":
      void enterMain();
      break;
    case "launch":
      void launchEmulator();
      break;
  }
});

root.addEventListener("change", (event) => {
  const target = event.target as HTMLInputElement | HTMLSelectElement;
  if (target.id === "eula-check") {
    state.accepted = (target as HTMLInputElement).checked;
    persistSetup();
    render();
  } else if (target.id === "setup-style") {
    const style = target.value as StylePref;
    prefs.style = style;
    applyStyle(style);
    savePrefs(prefs);
    render();
  } else if (target.id === "custom-path") {
    state.customPath = target.value;
    persistSetup();
  }
});

root.addEventListener("input", (event) => {
  const target = event.target as HTMLInputElement;
  if (target.id === "custom-path") {
    state.customPath = target.value;
  }
});

// Keyboard support for the modal.
document.addEventListener("keydown", (event) => {
  if (event.key === "Escape" && state.modal) {
    state.modal = "";
    render();
  }
});

/* --------------------------------- Boot ---------------------------------- */

render();
void loadEnvironment(true);

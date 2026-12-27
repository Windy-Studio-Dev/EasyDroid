// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 EasyDroid contributors

/**
 * In-window key-mapping panel for the emulator window.
 *
 * This replaces the separate `keypanel` window in the emulator flow: scheme
 * picking, the binding list and the rebind ("按下新键") flow all live inside
 * the emulator window. The host page hides the native crosvm pane while the
 * panel is open and shows it again when the panel closes.
 *
 * Edits are kept as a draft and written through the real `save_config` command
 * on 保存. The actual key-capture uses `set_key_capture(true)` so the native
 * low-level hook lets the pressed key reach the webview.
 */

import { invoke } from "@tauri-apps/api/core";
import { api, errorText } from "./api";
import { emIcon } from "./emulator-icons";
import { icon } from "./icons";
import { KEYCODE_OPTIONS, keyNameFromEvent, kindMeta } from "./keymap-editor";
import type { AppInfo, KeyBinding, KeyMapConfig, KeyMapScheme } from "./types";

export interface KeymapPanelOptions {
  onClose: () => void;
  /** True while the panel is listening for a host key. */
  onCaptureChange?: (capturing: boolean) => void;
}

export interface KeymapPanelHandle {
  destroy(): void;
}

type MessageTone = "info" | "ok" | "error";
type CaptureTarget = { target: "new" } | { target: "rebind"; id: string };
type NewMode = "keycode" | "text";

const KEYCODE_ZH: Record<string, string> = {
  KEYCODE_BACK: "返回",
  KEYCODE_HOME: "主页",
  KEYCODE_APP_SWITCH: "最近任务",
  KEYCODE_MENU: "菜单",
  KEYCODE_POWER: "电源",
  KEYCODE_WAKEUP: "唤醒",
  KEYCODE_VOLUME_UP: "音量 +",
  KEYCODE_VOLUME_DOWN: "音量 −",
  KEYCODE_CAMERA: "相机",
  KEYCODE_NOTIFICATION: "通知栏",
  KEYCODE_MEDIA_PLAY_PAUSE: "播放 / 暂停",
  KEYCODE_MEDIA_NEXT: "下一首",
  KEYCODE_MEDIA_PREVIOUS: "上一首",
  KEYCODE_ENTER: "回车",
  KEYCODE_TAB: "Tab 切换",
  KEYCODE_ESCAPE: "Esc",
  KEYCODE_DPAD_UP: "方向键上",
  KEYCODE_DPAD_DOWN: "方向键下",
  KEYCODE_DPAD_LEFT: "方向键左",
  KEYCODE_DPAD_RIGHT: "方向键右",
  KEYCODE_DPAD_CENTER: "方向键确认",
  KEYCODE_DEL: "删除",
  KEYCODE_FORWARD_DEL: "向后删除",
  KEYCODE_PAGE_UP: "上一页",
  KEYCODE_PAGE_DOWN: "下一页",
  KEYCODE_SEARCH: "搜索",
  KEYCODE_SETTINGS: "设置",
};

const KEY_LABELS: Record<string, string> = {
  Escape: "Esc",
  Space: "空格",
  Enter: "Enter",
  Tab: "Tab",
  Backspace: "Backspace",
  Up: "↑",
  Down: "↓",
  Left: "←",
  Right: "→",
  ShiftLeft: "左 Shift",
  ShiftRight: "右 Shift",
  CtrlLeft: "左 Ctrl",
  CtrlRight: "右 Ctrl",
  AltLeft: "左 Alt",
  AltRight: "右 Alt",
  Minus: "−",
  Equal: "=",
  Comma: ",",
  Period: ".",
  Slash: "/",
  Semicolon: ";",
  Quote: "'",
  Backquote: "`",
  BracketLeft: "[",
  BracketRight: "]",
  Backslash: "\\",
  Mouse1: "鼠标左键",
  Mouse2: "鼠标右键",
  Mouse3: "鼠标中键",
};

const DEFAULT_NAV: [string, string][] = [
  ["Escape", "KEYCODE_BACK"],
  ["F1", "KEYCODE_HOME"],
  ["F2", "KEYCODE_APP_SWITCH"],
];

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

function clone<T>(value: T): T {
  return JSON.parse(JSON.stringify(value)) as T;
}

function shortKeycode(code: string): string {
  return code.replace(/^KEYCODE_/, "");
}

function keycodeLabel(code: string): string {
  const short = shortKeycode(code);
  const zh = KEYCODE_ZH[code];
  return zh ? `${zh} · ${short}` : short;
}

function keyLabel(key: string): string {
  if (!key) return "—";
  return KEY_LABELS[key] ?? key;
}

function actionOf(binding: KeyBinding): { main: string; sub: string } {
  if (binding.text) return { main: `输入「${binding.text}」`, sub: "文本输入" };
  if (binding.kind === "system_key") {
    return {
      main: shortKeycode(binding.keycode),
      sub: KEYCODE_ZH[binding.keycode] ?? "Android 按键",
    };
  }
  const meta = kindMeta(binding.kind);
  return { main: meta.label, sub: meta.hint };
}

function validateText(value: string): string {
  if (!value) return "请输入要输入的文字。";
  if (value.length > 64) return "文字最长 64 个字符。";
  if (!/^[\x21-\x7E]+$/.test(value)) return "仅支持英文、数字和常见符号，不能包含空格或中文。";
  if (value.includes("%")) return "文字不能包含 % 符号。";
  if (value.startsWith("-")) return "文字不能以 - 开头。";
  return "";
}

function makeSystemBinding(key: string, keycode: string, text: string): KeyBinding {
  return {
    id: `key-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 6)}`,
    key,
    kind: "system_key",
    x: 50,
    y: 50,
    width: 0,
    height: 0,
    rotation: 0,
    trigger: "press",
    count: 3,
    intervalMs: 60,
    direction: "up",
    distance: 18,
    durationMs: 180,
    keys: { up: "W", down: "S", left: "A", right: "D" },
    directionMode: "tap",
    radius: 16,
    axisX: 60,
    axisY: 60,
    sensitivity: 1,
    resetOutside: true,
    castMode: "release",
    castRadius: 12,
    wheelRadius: 20,
    cancelKey: "",
    followDirection: false,
    dpadControl: "off",
    castOpMode: "swipe",
    stopWheelOnPress: false,
    tiltDegrees: 15,
    step: 12,
    scrollKeys: { first: "PageUp", second: "PageDown" },
    scrollStep: 25,
    zoomKeys: { first: "Equal", second: "Minus" },
    zoomAmount: 25,
    keycode,
    text,
  };
}

function activeScheme(config: KeyMapConfig): KeyMapScheme | undefined {
  return config.schemes.find((entry) => entry.id === config.active) ?? config.schemes[0];
}

function schemeOptions(config: KeyMapConfig, current: KeyMapScheme | undefined): string {
  if (config.schemes.length === 0) {
    return `<option value="">还没有方案</option>`;
  }
  return config.schemes
    .map(
      (entry) =>
        `<option value="${esc(entry.id)}" ${entry.id === current?.id ? "selected" : ""}>${esc(
          entry.name || entry.id,
        )}${entry.custom ? "" : "（默认）"}</option>`,
    )
    .join("");
}

export function mountKeymapPanel(
  container: HTMLElement,
  options: KeymapPanelOptions,
): KeymapPanelHandle {
  let info: AppInfo | null = null;
  let saved: KeyMapConfig | null = null;
  let draft: KeyMapConfig | null = null;
  let loading = true;
  let loadError = "";
  let saving = false;
  let message: { text: string; tone: MessageTone } = {
    text: "修改会先保存在草稿中，点击「保存」后写入模拟器配置。",
    tone: "info",
  };
  let capture: CaptureTarget | null = null;
  let captureHandler: ((event: KeyboardEvent) => void) | null = null;
  let newKey = "";
  let newMode: NewMode = "keycode";
  let newKeycode = "KEYCODE_BACK";
  let newText = "";
  let destroyed = false;

  function headHtml(): string {
    return `<header class="em-panel-head">
      <div class="em-panel-head__title">
        <span class="em-panel-head__glyph">${icon("keyboard", 18)}</span>
        <div class="em-panel-head__text">
          <h2>按键映射</h2>
          <p>在模拟器窗口内管理方案与键位，保存后立即写入配置</p>
        </div>
      </div>
      <button type="button" class="em-panel-close" data-km="close" title="关闭面板 (Esc)" aria-label="关闭按键映射">${icon("x", 18)}</button>
    </header>`;
  }

  function loadingShell(): string {
    return `<div class="em-panel__inner km">
      ${headHtml()}
      <div class="em-panel-state"><span class="em-spinner"></span><p>正在读取按键配置…</p></div>
    </div>`;
  }

  function errorShell(): string {
    return `<div class="em-panel__inner km">
      ${headHtml()}
      <div class="em-panel-state">
        <span class="em-panel-state__glyph">${icon("alert-triangle", 28)}</span>
        <strong>无法读取按键配置</strong>
        <p>${esc(loadError)}</p>
        <button type="button" class="em-primary-btn" data-km="retry">${icon("refresh", 14)} 重新加载</button>
      </div>
    </div>`;
  }

  function isDirty(): boolean {
    return Boolean(draft && saved && JSON.stringify(draft) !== JSON.stringify(saved));
  }

  function updateActive(edit: (scheme: KeyMapScheme) => KeyMapScheme): void {
    if (!draft) return;
    const current = activeScheme(draft);
    if (!current) return;
    draft = {
      ...draft,
      schemes: draft.schemes.map((entry) => (entry.id === current.id ? edit(entry) : entry)),
    };
  }

  function canAddNow(): boolean {
    if (!draft || !newKey) return false;
    const scheme = activeScheme(draft);
    if (!scheme || scheme.bindings.length >= 64) return false;
    if (newMode === "text") return newText.trim().length > 0;
    return true;
  }

  function syncAddState(): void {
    const button = container.querySelector<HTMLButtonElement>("[data-km='add']");
    if (button) button.disabled = !canAddNow();
  }

  function panelHtml(): string {
    if (!draft) return "";
    const scheme = activeScheme(draft);
    const bindings = scheme?.bindings ?? [];
    const dirty = isDirty();
    const capturingNew = capture?.target === "new";
    const canAdd = canAddNow();
    const atLimit = bindings.length >= 64;

    const rows = bindings
      .map((binding) => {
        const rebinding = capture?.target === "rebind" && capture.id === binding.id;
        const action = actionOf(binding);
        return `<div class="km-row${rebinding ? " is-listening" : ""}" data-id="${esc(binding.id)}">
          <span class="km-keycap${rebinding ? " km-keycap--listening" : ""}">${rebinding ? "按新键…" : esc(keyLabel(binding.key))}</span>
          <span class="km-row__arrow" aria-hidden="true">${emIcon("arrow-right", 14)}</span>
          <span class="km-row__action"><strong>${esc(action.main)}</strong><small>${esc(action.sub)}</small></span>
          <span class="km-row__tools">
            <button type="button" class="km-tool${rebinding ? " is-active" : ""}" data-km="rebind" data-id="${esc(binding.id)}" title="${rebinding ? "取消改键" : "改键"}" aria-label="${rebinding ? "取消改键" : `改键 ${esc(keyLabel(binding.key))}`}">${icon("keyboard", 15)}</button>
            <button type="button" class="km-tool km-tool--danger" data-km="remove" data-id="${esc(binding.id)}" title="删除这个按键" aria-label="删除这个按键">${icon("trash", 15)}</button>
          </span>
        </div>`;
      })
      .join("");

    const list = rows
      ? rows
      : `<div class="km-empty">
          <span class="km-empty__glyph">${icon("keyboard", 22)}</span>
          <strong>这个方案还没有按键</strong>
          <p>在左侧按下要使用的键盘按键，再选择它要发送的 Android 按键或输入的文字。</p>
          <button type="button" class="em-ghost-btn" data-km="seed">${icon("plus", 14)} 添加 Esc / F1 / F2 导航键</button>
        </div>`;

    const keycodeSelect = `<div class="em-select-wrap">
      <select class="em-select" data-km="keycode" aria-label="要发送的 Android 按键">
        ${KEYCODE_OPTIONS.map(
          (code) =>
            `<option value="${code}" ${code === newKeycode ? "selected" : ""}>${esc(keycodeLabel(code))}</option>`,
        ).join("")}
      </select>
      ${icon("chevron-down", 14, "em-select-wrap__chev")}
    </div>`;

    const textInput = `<input type="text" class="em-input" data-km="text" value="${esc(
      newText,
    )}" placeholder="例如 hello123（不支持空格和中文）" maxlength="64" spellcheck="false" autocomplete="off" aria-label="要输入的文字" />`;

    const actionField =
      newMode === "keycode"
        ? keycodeSelect
        : textInput;

    const saveDisabled = !dirty || saving;
    const saveLabel = saving
      ? "保存中…"
      : dirty
        ? `${icon("check", 15)} 保存`
        : `${icon("check", 15)} 已保存`;

    return `<div class="em-panel__inner km">
      ${headHtml()}
      <div class="km-body">
        <aside class="km-side">
          <section class="km-card">
            <div class="km-card__head">
              <span class="km-card__label">按键方案</span>
              <button type="button" class="km-link" data-km="scheme-rename" ${scheme ? "" : "disabled"}>重命名</button>
            </div>
            <div class="km-scheme">
              <div class="em-select-wrap">
                <select class="em-select" data-km="scheme" aria-label="按键方案" ${draft.schemes.length === 0 ? "disabled" : ""}>
                  ${schemeOptions(draft, scheme)}
                </select>
                ${icon("chevron-down", 14, "em-select-wrap__chev")}
              </div>
              <button type="button" class="em-soft-btn" data-km="scheme-new" title="新建按键方案">${icon("plus", 14)} 新建</button>
            </div>
            <div class="km-scheme__meta">
              <span>当前方案有 <b>${bindings.length}</b> 个按键</span>
              <button type="button" class="km-link km-link--danger" data-km="scheme-del" ${draft.schemes.length <= 1 ? "disabled" : ""}>删除方案</button>
            </div>
          </section>

          <section class="km-card km-card--add">
            <div class="km-card__head">
              <span class="km-card__label">添加按键</span>
              <span class="km-card__hint">${atLimit ? "已达 64 个上限" : "新增绑定"}</span>
            </div>
            <button type="button" class="km-capture${capturingNew ? " is-listening" : ""}" data-km="capture-new" aria-pressed="${capturingNew}">
              <span class="km-capture__key">${capturingNew ? "…" : newKey ? esc(keyLabel(newKey)) : icon("plus", 16)}</span>
              <span class="km-capture__text">
                <strong>${capturingNew ? "请按下键盘按键…" : newKey ? "重新按下新键" : "按下新键"}</strong>
                <small>${capturingNew ? "点击此处取消监听" : "点击后按下要绑定的键盘按键"}</small>
              </span>
            </button>
            <div class="km-mode" role="group" aria-label="动作类型">
              <button type="button" class="${newMode === "keycode" ? "is-active" : ""}" data-km="mode" data-mode="keycode" aria-pressed="${newMode === "keycode"}">发送按键</button>
              <button type="button" class="${newMode === "text" ? "is-active" : ""}" data-km="mode" data-mode="text" aria-pressed="${newMode === "text"}">输入文字</button>
            </div>
            <div class="km-field">${actionField}</div>
            <button type="button" class="em-primary-btn km-add" data-km="add" ${canAdd ? "" : "disabled"}>${icon("plus", 15)} 添加到当前方案</button>
            <p class="km-note">添加后点击右下角「保存」才会写入配置。文字仅支持英文、数字和常见符号。</p>
          </section>
        </aside>

        <section class="km-list-card">
          <div class="km-list-head">
            <div>
              <h3>${scheme ? esc(scheme.name || scheme.id) : "还没有方案"}<span class="km-badge">${scheme?.custom ? "自定义" : "默认"}</span></h3>
              <p>当前方案的按键绑定，点击右侧按钮改键或删除</p>
            </div>
            <span class="km-count">${bindings.length} 个按键</span>
          </div>
          <div class="km-list">${list}</div>
        </section>
      </div>

      <footer class="km-foot">
        <p class="km-msg" data-tone="${message.tone}" id="km-message" role="status">${esc(message.text)}</p>
        <button type="button" class="em-ghost-btn" data-km="discard" ${!dirty || saving ? "disabled" : ""}>放弃更改</button>
        <button type="button" class="em-primary-btn" data-km="save" ${saveDisabled ? "disabled" : ""}>${saveLabel}</button>
      </footer>
    </div>`;
  }

  function render(): void {
    if (destroyed) return;
    if (loading) {
      container.innerHTML = loadingShell();
      return;
    }
    if (!draft || !info) {
      container.innerHTML = errorShell();
      return;
    }
    container.innerHTML = panelHtml();
  }

  function say(text: string, tone: MessageTone): void {
    message = { text, tone };
    const el = container.querySelector<HTMLElement>("#km-message");
    if (el) {
      el.textContent = text;
      el.dataset.tone = tone;
    }
  }

  async function load(): Promise<void> {
    loading = true;
    loadError = "";
    render();
    try {
      const next = await api.appInfo();
      if (destroyed) return;
      info = next;
      saved = clone(next.config.keyMap);
      draft = clone(next.config.keyMap);
      loading = false;
      render();
    } catch (error) {
      if (destroyed) return;
      loading = false;
      loadError = errorText(error);
      render();
    }
  }

  /* ------------------------------ Capture ------------------------------ */

  function releaseListener(): void {
    if (captureHandler) {
      window.removeEventListener("keydown", captureHandler, true);
      captureHandler = null;
    }
  }

  /**
   * Stop listening for the next key. The host hook stays in capture mode for
   * the panel's whole lifetime (see the mount call below) so typing in the
   * text field never fires guest hotkeys and Esc can close the panel; the
   * flag is released in `destroy()`.
   */
  function endCapture(): void {
    if (!capture && !captureHandler) return;
    releaseListener();
    capture = null;
    options.onCaptureChange?.(false);
    void invoke("set_key_capture", { active: true }).catch(() => undefined);
  }

  function beginCapture(target: CaptureTarget): void {
    if (destroyed) return;
    releaseListener();
    capture = target;
    options.onCaptureChange?.(true);
    void invoke("set_key_capture", { active: true }).catch((error) => {
      say(`无法暂停系统热键：${errorText(error)}`, "error");
    });
    render();
    // Listen straight away: the invoke above pauses the native hook, and any
    // key that still reaches the webview is meant for this capture. Waiting on
    // a timer here only created a window where the press was lost.
    captureHandler = (event: KeyboardEvent) => {
      if (!capture) return;
      if (event.repeat) {
        event.preventDefault();
        event.stopPropagation();
        return;
      }
      event.preventDefault();
      event.stopPropagation();
      const name = keyNameFromEvent(event);
      if (!name) {
        say("这个按键无法识别，请换一个键试试。", "error");
        return;
      }
      acceptKey(name);
    };
    window.addEventListener("keydown", captureHandler, true);
  }

  function acceptKey(name: string): void {
    if (!draft || !capture) return;
    const scheme = activeScheme(draft);
    if (!scheme) return;
    const target = capture;
    const duplicate = scheme.bindings.find(
      (binding) =>
        binding.key === name && !(target.target === "rebind" && binding.id === target.id),
    );
    if (duplicate) {
      say(
        `「${keyLabel(name)}」已经绑定了「${actionOf(duplicate).main}」，请换一个键，或先删除原绑定。`,
        "error",
      );
      return;
    }
    if (target.target === "new") {
      newKey = name;
      say(`已选择「${keyLabel(name)}」，再选择动作并点击「添加到当前方案」。`, "info");
    } else {
      const id = target.id;
      updateActive((current) => ({
        ...current,
        bindings: current.bindings.map((binding) =>
          binding.id === id ? { ...binding, key: name } : binding,
        ),
      }));
      const binding = activeScheme(draft)?.bindings.find((entry) => entry.id === id);
      say(
        `已将按键改为「${keyLabel(name)}」${binding ? `，发送「${actionOf(binding).main}」` : ""}，记得点击「保存」。`,
        "ok",
      );
    }
    endCapture();
    render();
  }

  /* ------------------------------ Actions ------------------------------ */

  function toggleNewCapture(): void {
    if (capture?.target === "new") {
      endCapture();
      render();
      return;
    }
    beginCapture({ target: "new" });
  }

  function toggleRebind(id: string): void {
    if (capture?.target === "rebind" && capture.id === id) {
      endCapture();
      render();
      return;
    }
    beginCapture({ target: "rebind", id });
  }

  function addBinding(): void {
    if (!draft || !newKey || !canAddNow()) return;
    const scheme = activeScheme(draft);
    if (!scheme) return;
    if (scheme.bindings.some((binding) => binding.key === newKey)) {
      say(`「${keyLabel(newKey)}」已经在这个方案中，请先删除或改键。`, "error");
      return;
    }
    let text = "";
    if (newMode === "text") {
      text = newText.trim();
      const invalid = validateText(text);
      if (invalid) {
        say(invalid, "error");
        return;
      }
    }
    const binding = makeSystemBinding(
      newKey,
      newMode === "text" ? "KEYCODE_BACK" : newKeycode,
      text,
    );
    const label = keyLabel(newKey);
    const action = actionOf(binding);
    updateActive((current) => ({ ...current, bindings: [...current.bindings, binding] }));
    newKey = "";
    newText = "";
    newMode = "keycode";
    newKeycode = "KEYCODE_BACK";
    say(`已添加「${label} → ${action.main}」，点击「保存」后写入配置。`, "ok");
    render();
  }

  function removeBinding(id: string): void {
    if (!draft) return;
    if (capture?.target === "rebind" && capture.id === id) endCapture();
    const removed = activeScheme(draft)?.bindings.find((binding) => binding.id === id);
    updateActive((current) => ({
      ...current,
      bindings: current.bindings.filter((binding) => binding.id !== id),
    }));
    say(
      removed
        ? `已删除「${keyLabel(removed.key)} → ${actionOf(removed).main}」，点击「保存」后写入配置。`
        : "已删除按键。",
      "ok",
    );
    render();
  }

  function seedDefaults(): void {
    if (!draft) return;
    updateActive((current) => {
      const existing = new Set(current.bindings.map((binding) => binding.key));
      const additions = DEFAULT_NAV.filter(([key]) => !existing.has(key)).map(([key, code]) =>
        makeSystemBinding(key, code, ""),
      );
      return { ...current, bindings: [...current.bindings, ...additions] };
    });
    say("已添加 Esc / F1 / F2 导航键，点击「保存」后写入配置。", "ok");
    render();
  }

  function createScheme(): void {
    if (!draft) return;
    if (draft.schemes.length >= 32) {
      say("最多支持 32 个方案。", "error");
      return;
    }
    let n = draft.schemes.length + 1;
    let name = `方案 ${n}`;
    const names = new Set(draft.schemes.map((entry) => entry.name));
    while (names.has(name)) name = `方案 ${++n}`;
    let id = `scheme-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 6)}`;
    while (draft.schemes.some((entry) => entry.id === id)) {
      id = `scheme-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 6)}`;
    }
    const scheme: KeyMapScheme = { id, name, bindings: [], custom: true };
    draft = { ...draft, active: id, schemes: [...draft.schemes, scheme] };
    say(`已新建方案「${name}」，在左侧添加按键后点击「保存」。`, "ok");
    render();
  }

  function renameScheme(): void {
    if (!draft) return;
    const scheme = activeScheme(draft);
    if (!scheme) return;
    const next = window.prompt("方案名称", scheme.name);
    if (next === null) return;
    const name = next.trim().slice(0, 40);
    if (!name || name === scheme.name) return;
    updateActive((current) => ({ ...current, name }));
    say(`已重命名为「${name}」，点击「保存」后写入配置。`, "ok");
    render();
  }

  function deleteScheme(): void {
    if (!draft || draft.schemes.length <= 1) return;
    const scheme = activeScheme(draft);
    if (!scheme) return;
    if (capture) endCapture();
    const remaining = draft.schemes.filter((entry) => entry.id !== scheme.id);
    draft = { ...draft, active: remaining[0]?.id ?? "", schemes: remaining };
    say(`已删除方案「${scheme.name}」，点击「保存」后写入配置。`, "ok");
    render();
  }

  function discard(): void {
    if (!draft || !saved) return;
    if (capture) endCapture();
    draft = clone(saved);
    newKey = "";
    newText = "";
    newMode = "keycode";
    newKeycode = "KEYCODE_BACK";
    say("已放弃未保存的更改。", "info");
    render();
  }

  async function save(): Promise<void> {
    if (!draft || !info || saving) return;
    if (!isDirty()) return;
    if (capture) endCapture();
    saving = true;
    const next = clone(draft);
    next.updatedAt = new Date().toISOString();
    draft = next;
    render();
    try {
      const stored = await api.saveConfig({ ...info.config, keyMap: next });
      if (destroyed) return;
      info = stored ? { ...info, config: stored } : { ...info, config: { ...info.config, keyMap: next } };
      saved = clone(info.config.keyMap);
      draft = clone(info.config.keyMap);
      saving = false;
      say("已保存，新的按键配置已写入。", "ok");
      // Push the fresh map to the hint overlay; the overlay also polls, so a
      // failure here (e.g. no overlay window) is harmless.
      void invoke("notify_overlay", { mode: "play", config: draft }).catch(() => undefined);
      render();
    } catch (error) {
      if (destroyed) return;
      saving = false;
      say(`保存失败：${errorText(error)}`, "error");
      render();
    }
  }

  /* ----------------------------- Events -------------------------------- */

  function onClick(event: MouseEvent): void {
    if (destroyed) return;
    const el = (event.target as HTMLElement | null)?.closest<HTMLElement>("[data-km]");
    if (!el || !container.contains(el)) return;
    switch (el.dataset.km) {
      case "close":
        options.onClose();
        break;
      case "retry":
        void load();
        break;
      case "scheme-new":
        createScheme();
        break;
      case "scheme-rename":
        renameScheme();
        break;
      case "scheme-del":
        deleteScheme();
        break;
      case "mode": {
        const mode = el.dataset.mode;
        if (mode !== "keycode" && mode !== "text") break;
        if (capture) endCapture();
        newMode = mode;
        render();
        break;
      }
      case "capture-new":
        toggleNewCapture();
        break;
      case "add":
        addBinding();
        break;
      case "rebind": {
        const id = el.dataset.id;
        if (id) toggleRebind(id);
        break;
      }
      case "remove": {
        const id = el.dataset.id;
        if (id) removeBinding(id);
        break;
      }
      case "seed":
        seedDefaults();
        break;
      case "discard":
        discard();
        break;
      case "save":
        void save();
        break;
      default:
        break;
    }
  }

  function onChange(event: Event): void {
    const el = event.target as HTMLSelectElement | null;
    if (!el || !container.contains(el)) return;
    if (el.dataset.km === "scheme" && draft) {
      if (!draft.schemes.some((entry) => entry.id === el.value)) return;
      if (capture) endCapture();
      draft = { ...draft, active: el.value };
      say("已切换方案，点击「保存」后写入配置。", "info");
      render();
    } else if (el.dataset.km === "keycode") {
      newKeycode = el.value;
    }
  }

  function onInput(event: Event): void {
    const el = event.target as HTMLInputElement | null;
    if (!el || el.dataset.km !== "text") return;
    newText = el.value;
    syncAddState();
  }

  container.addEventListener("click", onClick);
  container.addEventListener("change", onChange);
  container.addEventListener("input", onInput);

  // The panel owns the host keyboard while it is open: the low-level hook must
  // let keys reach the webview so the capture flow, text inputs and Esc-to-close
  // work. `beginCapture` re-asserts this; `destroy()` releases it.
  void invoke("set_key_capture", { active: true }).catch(() => undefined);

  render();
  void load();

  return {
    destroy(): void {
      if (destroyed) return;
      destroyed = true;
      releaseListener();
      if (capture) {
        capture = null;
        options.onCaptureChange?.(false);
      }
      container.removeEventListener("click", onClick);
      container.removeEventListener("change", onChange);
      container.removeEventListener("input", onInput);
      void invoke("set_key_capture", { active: false }).catch(() => undefined);
    },
  };
}

// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 EasyDroid contributors

/**
 * Key-mapping editor.
 *
 * This runs *inside the overlay window*, over the emulator picture — the same
 * place MuMu puts it. It is not part of the main window's navigation.
 *
 * Interaction, matching MuMu's guide:
 *
 * - right-click empty space → the control palette, and the control is added at
 *   that exact spot;
 * - drag a control to move it; drag its corner to resize a region;
 * - click a control to select it and edit its parameters in the side panel;
 * - the panel is updated **in place**: nothing here calls a page-level render,
 *   so the view never jumps while you click.
 */

import { invoke } from "@tauri-apps/api/core";
import { icon } from "./icons";
import { errorText } from "./api";
import type {
  CastMode,
  DirectionMode,
  DpadControl,
  FourKeys,
  InputDevice,
  KeyBinding,
  KeyKind,
  KeyMapConfig,
  KeyMapScheme,
  SwipeDirection,
  TriggerMode,
} from "./types";

/* ------------------------------ Vocabulary ----------------------------- */

interface KindMeta {
  kind: KeyKind;
  label: string;
  device: InputDevice;
  hint: string;
}

/** The palette, in the guide's order and grouping. */
export const KINDS: KindMeta[] = [
  { kind: "tap", label: "点击按键", device: "keyboard_mouse", hint: "按下即模拟一次点击" },
  { kind: "repeat", label: "连击按键", device: "keyboard_mouse", hint: "同一位置多次点击" },
  { kind: "swipe", label: "滑动键位", device: "keyboard_mouse", hint: "朝指定方向滑动" },
  { kind: "dpad", label: "方向按键", device: "keyboard_mouse", hint: "放在轮盘上控制方向" },
  { kind: "aim", label: "准星键", device: "keyboard_mouse", hint: "鼠标移动视角" },
  { kind: "view_move", label: "视角移动", device: "keyboard_mouse", hint: "按键转动视角" },
  { kind: "fire", label: "开火/攻击键", device: "keyboard_mouse", hint: "配合准星，鼠标左键开火" },
  { kind: "walk_right", label: "右键行走", device: "keyboard_mouse", hint: "右键点击处移动" },
  { kind: "cast", label: "技能施法", device: "keyboard_mouse", hint: "按鼠标位置施法" },
  { kind: "gravity", label: "重力感应", device: "keyboard_mouse", hint: "模拟倾斜（暂不可用）" },
  { kind: "scroll", label: "滚动键", device: "keyboard_mouse", hint: "模拟上下滚动" },
  { kind: "zoom", label: "缩放键", device: "keyboard_mouse", hint: "模拟放大缩小" },
  { kind: "observe", label: "观察键", device: "keyboard_mouse", hint: "自由观察四周" },
  { kind: "left_stick", label: "左摇杆", device: "gamepad", hint: "手柄左摇杆控制方向" },
  { kind: "right_stick", label: "右摇杆", device: "gamepad", hint: "手柄右摇杆转动视角" },
  { kind: "system_key", label: "系统按键", device: "keyboard_mouse", hint: "发送 Android 按键" },
];

export function kindMeta(kind: KeyKind): KindMeta {
  return KINDS.find((entry) => entry.kind === kind) ?? KINDS[0];
}

const KEYCODE_OPTIONS = [
  "KEYCODE_BACK",
  "KEYCODE_HOME",
  "KEYCODE_APP_SWITCH",
  "KEYCODE_MENU",
  "KEYCODE_POWER",
  "KEYCODE_WAKEUP",
  "KEYCODE_VOLUME_UP",
  "KEYCODE_VOLUME_DOWN",
  "KEYCODE_CAMERA",
  "KEYCODE_NOTIFICATION",
  "KEYCODE_MEDIA_PLAY_PAUSE",
  "KEYCODE_MEDIA_NEXT",
  "KEYCODE_MEDIA_PREVIOUS",
  "KEYCODE_ENTER",
  "KEYCODE_TAB",
  "KEYCODE_ESCAPE",
  "KEYCODE_DPAD_UP",
  "KEYCODE_DPAD_DOWN",
  "KEYCODE_DPAD_LEFT",
  "KEYCODE_DPAD_RIGHT",
  "KEYCODE_DPAD_CENTER",
  "KEYCODE_DEL",
  "KEYCODE_FORWARD_DEL",
  "KEYCODE_PAGE_UP",
  "KEYCODE_PAGE_DOWN",
  "KEYCODE_SEARCH",
  "KEYCODE_SETTINGS",
];

/* -------------------------------- Model -------------------------------- */

function newBinding(kind: KeyKind, x: number, y: number, index: number): KeyBinding {
  const base: KeyBinding = {
    id: `k${Date.now().toString(36)}${index}`,
    key: "",
    kind,
    x: round(x),
    y: round(y),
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
    keycode: "KEYCODE_BACK",
    text: "",
  };

  switch (kind) {
    case "tap":
      return { ...base, key: "Space" };
    case "repeat":
      return { ...base, key: "Space", count: 5, intervalMs: 50 };
    case "swipe":
      return { ...base, key: "F", distance: 22 };
    case "dpad":
      return { ...base, key: "W", radius: 16, directionMode: "swipe" };
    case "aim":
      return { ...base, axisX: 60, axisY: 60 };
    case "view_move":
      return { ...base, key: "Up", step: 12 };
    case "fire":
      return { ...base, key: "Mouse1" };
    case "walk_right":
      return { ...base, key: "Mouse2" };
    case "cast":
      return { ...base, key: "Q", distance: 20, durationMs: 220 };
    case "gravity":
      return { ...base, key: "G", tiltDegrees: 15 };
    case "scroll":
      return { ...base, key: "PageUp" };
    case "zoom":
      return { ...base, key: "Equal" };
    case "observe":
      return { ...base, key: "Mouse2", axisX: 70, axisY: 70 };
    case "left_stick":
      return { ...base, key: "PadLeft", radius: 16, directionMode: "swipe" };
    case "right_stick":
      return { ...base, key: "PadRight", radius: 14 };
    case "system_key":
      return { ...base, key: "F1", keycode: "KEYCODE_BACK" };
    default:
      return base;
  }
}

function round(value: number): number {
  return Math.round(value * 10) / 10;
}

function clamp(value: number, min: number, max: number): number {
  return Math.min(max, Math.max(min, value));
}

/* -------------------------------- Editor ------------------------------- */

export interface EditorOptions {
  /** Root element the editor draws into. */
  container: HTMLElement;
  /** Current key map. */
  config: () => KeyMapConfig;
  /** Persist a change. */
  commit: (next: KeyMapConfig, persist?: boolean) => Promise<void>;
  /** Device resolution, to keep the canvas in proportion. */
  resolution: () => { width: number; height: number };
  /** Leave edit mode. */
  exit: () => void;
  /**
   * Optional hook to notify the emulator window that the user started or
   * stopped capturing the next key ("点击绑定"). While capturing, the native
   * hotkey hook is paused on the host so the pressed key reaches this editor
   * instead of being swallowed; `listening: false` resumes it.
   */
  onListeningChange?: (listening: boolean) => void;
}

interface Selection {
  id: string | null;
  palette: { x: number; y: number } | null;
  listening: boolean;
}

/**
 * Mounts the editor. Everything is event-driven; only structural changes
 * (adding/removing a control, switching scheme) rebuild a subtree, and even then
 * the scrollable side panel is updated in place.
 */
export function mountEditor(options: EditorOptions): () => void {
  const { container } = options;
  const selection: Selection = { id: null, palette: null, listening: false };
  const setListening = (listening: boolean): void => {
    if (selection.listening === listening) return;
    selection.listening = listening;
    options.onListeningChange?.(listening);
  };

  container.innerHTML = layout();
  const stage = container.querySelector<HTMLElement>("#km-stage")!;
  const props = container.querySelector<HTMLElement>("#km-props")!;
  const schemeSelect = container.querySelector<HTMLSelectElement>("#km-scheme")!;

  const scheme = (): KeyMapScheme | undefined => {
    const config = options.config();
    return config.schemes.find((entry) => entry.id === config.active) ?? config.schemes[0];
  };

  const editScheme = async (
    edit: (scheme: KeyMapScheme) => KeyMapScheme,
    persist = true,
  ): Promise<void> => {
    const config = options.config();
    const current = scheme();
    if (!current) return;
    const next: KeyMapConfig = {
      ...config,
      schemes: config.schemes.map((entry) =>
        entry.id === current.id ? edit(entry) : entry,
      ),
    };
    await options.commit(next, persist);
  };

  const patch = async (
    changes: Partial<KeyBinding>,
    persist = true,
  ): Promise<void> => {
    if (!selection.id) return;
    const id = selection.id;
    await editScheme(
      (current) => ({
        ...current,
        bindings: current.bindings.map((entry) =>
          entry.id === id ? { ...entry, ...changes } : entry,
        ),
      }),
      persist,
    );
    // Only the affected chip and the property panel need updating.
    updateChip(id);
    if (persist) renderProps();
  };

  /* ------------------------------ Canvas ------------------------------ */

  /** Redraw one chip in place; never touches the rest of the DOM. */
  const updateChip = (id: string): void => {
    const binding = scheme()?.bindings.find((entry) => entry.id === id);
    const chip = stage.querySelector<HTMLElement>(`[data-chip="${cssEscape(id)}"]`);
    if (!binding || !chip) return;
    chip.style.left = `${binding.x}%`;
    chip.style.top = `${binding.y}%`;
    chip.style.transform = `translate(-50%, -50%) rotate(${binding.rotation}deg)`;
    const region = regionSize(binding);
    if (region) {
      chip.style.width = `${region.width}%`;
      chip.style.height = `${region.height}%`;
      chip.classList.add("chip-region");
    } else {
      chip.style.width = "";
      chip.style.height = "";
      chip.classList.remove("chip-region");
    }
    chip.querySelector(".chip-key")!.textContent = binding.key || "—";
    chip.querySelector(".chip-kind")!.textContent = kindMeta(binding.kind).label;
  };

  const renderStage = (): void => {
    const current = scheme();
    const config = options.config();
    stage.innerHTML = "";
    stage.appendChild(paletteLayer());
    if (!current) return;
    for (const binding of current.bindings) {
      stage.appendChild(chipElement(binding, config.hintOpacity, config.showHints));
    }
    if (current.bindings.length === 0) {
      const empty = document.createElement("div");
      empty.className = "stage-empty";
      empty.textContent = "在画布上右键添加按键";
      stage.appendChild(empty);
    }
  };

  const chipElement = (
    binding: KeyBinding,
    opacity: number,
    showHints: boolean,
  ): HTMLElement => {
    const chip = document.createElement("div");
    chip.className = "chip";
    chip.dataset.chip = binding.id;
    chip.dataset.selected = String(binding.id === selection.id);
    chip.style.left = `${binding.x}%`;
    chip.style.top = `${binding.y}%`;
    chip.style.transform = `translate(-50%, -50%) rotate(${binding.rotation}deg)`;
    chip.style.opacity = String(showHints ? opacity : 0.35);

    const region = regionSize(binding);
    if (region) {
      chip.classList.add("chip-region");
      chip.style.width = `${region.width}%`;
      chip.style.height = `${region.height}%`;
    }

    const key = document.createElement("span");
    key.className = "chip-key";
    key.textContent = binding.key || "—";

    const kind = document.createElement("span");
    kind.className = "chip-kind";
    kind.textContent = kindMeta(binding.kind).label;

    chip.append(key, kind);

    if (binding.id === selection.id) {
      const remove = document.createElement("button");
      remove.className = "chip-remove";
      remove.title = "删除按键";
      remove.innerHTML = icon("x", 14);
      remove.addEventListener("click", async (event) => {
        event.stopPropagation();
        await deleteBinding(binding.id);
      });
      chip.appendChild(remove);

      if (region) {
        const handle = document.createElement("span");
        handle.className = "chip-resize";
        handle.dataset.resize = binding.id;
        chip.appendChild(handle);
      }
    }
    return chip;
  };

  const regionSize = (
    binding: KeyBinding,
  ): { width: number; height: number } | null => {
    const isRegion = ["aim", "dpad", "left_stick", "observe", "view_move"].includes(
      binding.kind,
    );
    if (!isRegion) return null;
    const fallback =
      binding.kind === "dpad" || binding.kind === "left_stick"
        ? binding.radius * 2
        : binding.kind === "aim" || binding.kind === "observe" || binding.kind === "view_move"
          ? binding.axisX
          : 0;
    const width = binding.width > 0 ? binding.width : fallback;
    const height =
      binding.height > 0
        ? binding.height
        : binding.kind === "dpad" || binding.kind === "left_stick"
          ? width
          : binding.axisY || fallback;
    if (width <= 0) return null;
    return { width, height: height || width };
  };

  const paletteLayer = (): HTMLElement => {
    const layer = document.createElement("div");
    layer.className = "palette";
    layer.id = "km-palette";
    if (!selection.palette) {
      layer.hidden = true;
      return layer;
    }
    layer.hidden = false;
    layer.style.left = `${selection.palette.x}%`;
    layer.style.top = `${selection.palette.y}%`;

    const device = options.config().device;
    const entries = KINDS.filter((entry) => entry.device === device);
    for (const entry of entries) {
      const button = document.createElement("button");
      button.className = "palette-item";
      button.dataset.add = entry.kind;
      button.title = entry.hint;
      button.textContent = entry.label;
      button.addEventListener("click", async (event) => {
        event.stopPropagation();
        await addBinding(entry.kind);
      });
      layer.appendChild(button);
    }
    return layer;
  };

  /* ----------------------------- Mutations ---------------------------- */

  const addBinding = async (kind: KeyKind): Promise<void> => {
    const position = selection.palette;
    const current = scheme();
    if (!position || !current) return;
    const binding = newBinding(kind, position.x, position.y, current.bindings.length);
    await editScheme((entry) => ({ ...entry, bindings: [...entry.bindings, binding] }));
    selection.id = binding.id;
    selection.palette = null;
    renderStage();
    renderProps();
  };

  const deleteBinding = async (id: string): Promise<void> => {
    await editScheme((current) => ({
      ...current,
      bindings: current.bindings.filter((entry) => entry.id !== id),
    }));
    if (selection.id === id) selection.id = null;
    renderStage();
    renderProps();
  };

  /* ------------------------------ Pointer ----------------------------- */

  stage.addEventListener("contextmenu", (event) => {
    event.preventDefault();
    const rect = stage.getBoundingClientRect();
    selection.palette = {
      x: clamp(((event.clientX - rect.left) / rect.width) * 100, 3, 82),
      y: clamp(((event.clientY - rect.top) / rect.height) * 100, 3, 88),
    };
    selection.id = null;
    renderStage();
    renderProps();
  });

  stage.addEventListener("click", (event) => {
    const target = event.target as HTMLElement;
    if (target.closest("#km-palette")) return;
    const chip = target.closest<HTMLElement>("[data-chip]");
    if (!chip) {
      if (selection.palette || selection.id) {
        selection.palette = null;
        selection.id = null;
        renderStage();
        renderProps();
      }
      return;
    }
    const id = chip.dataset.chip ?? null;
    if (id === selection.id) return;
    selection.id = id;
    selection.palette = null;
    renderStage();
    renderProps();
  });

  stage.addEventListener("pointerdown", (event) => {
    const target = event.target as HTMLElement;
    if (event.button !== 0) return;
    if (target.closest(".chip-remove")) return;

    const resizeHandle = target.closest<HTMLElement>("[data-resize]");
    if (resizeHandle) {
      startResize(resizeHandle.dataset.resize!, event);
      return;
    }

    const chip = target.closest<HTMLElement>("[data-chip]");
    if (!chip) return;
    startDrag(chip.dataset.chip!, event);
  });

  const startDrag = (id: string, event: PointerEvent): void => {
    const binding = scheme()?.bindings.find((entry) => entry.id === id);
    if (!binding) return;
    if (selection.id !== id) {
      selection.id = id;
      renderStage();
      renderProps();
    }
    const rect = stage.getBoundingClientRect();
    const offsetX = ((event.clientX - rect.left) / rect.width) * 100 - binding.x;
    const offsetY = ((event.clientY - rect.top) / rect.height) * 100 - binding.y;
    let frame = 0;
    let latest: { x: number; y: number } | null = null;

    const move = (moveEvent: PointerEvent) => {
      const bounds = stage.getBoundingClientRect();
      latest = {
        x: clamp(((moveEvent.clientX - bounds.left) / bounds.width) * 100 - offsetX, 1, 99),
        y: clamp(((moveEvent.clientY - bounds.top) / bounds.height) * 100 - offsetY, 1, 99),
      };
      // Coalesce to one update per frame so dragging stays smooth.
      if (frame) return;
      frame = window.requestAnimationFrame(() => {
        frame = 0;
        if (!latest) return;
        void patch({ x: round(latest.x), y: round(latest.y) }, false);
      });
    };

    const up = () => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
      if (frame) window.cancelAnimationFrame(frame);
      void options.commit(options.config(), true);
      renderProps();
    };

    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
  };

  const startResize = (id: string, event: PointerEvent): void => {
    const binding = scheme()?.bindings.find((entry) => entry.id === id);
    if (!binding) return;
    const rect = stage.getBoundingClientRect();
    const startX = ((event.clientX - rect.left) / rect.width) * 100;
    const startY = ((event.clientY - rect.top) / rect.height) * 100;
    const baseWidth = binding.width || regionSize(binding)?.width || 20;
    const baseHeight = binding.height || regionSize(binding)?.height || 20;

    const move = (moveEvent: PointerEvent) => {
      const bounds = stage.getBoundingClientRect();
      const x = ((moveEvent.clientX - bounds.left) / bounds.width) * 100;
      const y = ((moveEvent.clientY - bounds.top) / bounds.height) * 100;
      const width = clamp(baseWidth + (x - startX) * 2, 5, 100);
      const height = clamp(baseHeight + (y - startY) * 2, 5, 100);
      void patch({ width: round(width), height: round(height) }, false);
    };
    const up = () => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
      void options.commit(options.config(), true);
      renderProps();
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
  };

  /* ------------------------------ Properties -------------------------- */

  /**
   * Rebuild the property panel. The panel is a separate scroll container, and
   * this function preserves its scroll offset so editing a value never moves it.
   */
  const renderProps = (): void => {
    const offset = props.scrollTop;
    const binding = scheme()?.bindings.find((entry) => entry.id === selection.id);
    props.innerHTML = binding ? propsMarkup(binding) : schemeMarkup();
    props.scrollTop = offset;
    attachProps(binding);
  };

  const schemeMarkup = (): string => {
    const config = options.config();
    return `
      <div class="prop-group">
        <div class="prop-title">显示</div>
        <label class="row">
          <span>显示按键提示</span>
          <span class="switch" id="p-show-hints" data-on="${config.showHints}"></span>
        </label>
        <div class="prop-label">按键提示透明度 <span id="p-opacity-value">${Math.round(config.hintOpacity * 100)}%</span></div>
        <input class="slider" id="p-opacity" type="range" min="15" max="100" step="1" value="${Math.round(config.hintOpacity * 100)}" />
        <div class="prop-label">灵敏度 <span id="p-sens-value">${config.sensitivity.toFixed(2)}×</span></div>
        <input class="slider" id="p-sens" type="range" min="10" max="300" step="5" value="${Math.round(config.sensitivity * 100)}" />
      </div>
      <p class="prop-hint">在画布上右键添加按键，点击按键编辑属性。</p>`;
  };

  const propsMarkup = (binding: KeyBinding): string => {
    const meta = kindMeta(binding.kind);
    const rows: string[] = [];

    rows.push(`
      <div class="prop-group">
        <div class="prop-title">${meta.label}</div>
        <p class="prop-hint">${meta.hint}</p>
        ${
          meta.kind === "gravity"
            ? `<p class="prop-warn">当前 QEMU 设备模型不提供传感器接口，此键暂不会生效。</p>`
            : ""
        }
        <div class="prop-label">触发键</div>
        <button class="bind-btn" id="p-bind">
          <span class="mono">${escapeHtml(binding.key || "（点击后按下按键）")}</span>
          <span class="bind-state">${selection.listening ? "监听中…" : "点击绑定"}</span>
        </button>
        <div class="prop-label">类型</div>
        <select id="p-kind">
          ${KINDS.filter((entry) => entry.device === meta.device)
            .map(
              (entry) =>
                `<option value="${entry.kind}" ${entry.kind === binding.kind ? "selected" : ""}>${entry.label}</option>`,
            )
            .join("")}
        </select>
      </div>`);

    if (binding.kind === "repeat") {
      rows.push(`
        <div class="prop-group">
          <div class="prop-title">连击</div>
          <div class="grid2">
            <div><div class="prop-label">次数</div><input id="p-count" type="number" min="1" max="50" value="${binding.count}" /></div>
            <div><div class="prop-label">间隔(ms)</div><input id="p-interval" type="number" min="10" max="5000" step="10" value="${binding.intervalMs}" /></div>
          </div>
          <div class="prop-label">触发方式</div>
          <select id="p-trigger">
            <option value="press" ${binding.trigger === "press" ? "selected" : ""}>按键后触发</option>
            <option value="hold" ${binding.trigger === "hold" ? "selected" : ""}>长按触发</option>
          </select>
        </div>`);
    }

    if (binding.kind === "swipe" || binding.kind === "cast") {
      rows.push(`
        <div class="prop-group">
          <div class="prop-title">方向与距离</div>
          <div class="seg" id="p-direction">
            ${(["up", "down", "left", "right"] as SwipeDirection[])
              .map(
                (direction) =>
                  `<button data-direction="${direction}" data-active="${binding.direction === direction}">${labelDirection(direction)}</button>`,
              )
              .join("")}
          </div>
          <div class="grid2">
            <div><div class="prop-label">距离(%)</div><input id="p-distance" type="number" min="1" max="100" value="${binding.distance}" /></div>
            <div><div class="prop-label">时长(ms)</div><input id="p-duration" type="number" min="20" max="5000" step="10" value="${binding.durationMs}" /></div>
          </div>
        </div>`);
    }

    if (binding.kind === "cast") {
      rows.push(`
        <div class="prop-group">
          <div class="prop-title">施法</div>
          <div class="prop-label">施法时机</div>
          <select id="p-cast-mode">
            <option value="release" ${binding.castMode === "release" ? "selected" : ""}>松开释放</option>
            <option value="immediate" ${binding.castMode === "immediate" ? "selected" : ""}>立即释放</option>
            <option value="manual" ${binding.castMode === "manual" ? "selected" : ""}>手动释放</option>
          </select>
          <div class="grid2">
            <div><div class="prop-label">施法半径</div><input id="p-cast-radius" type="number" min="1" max="60" value="${binding.castRadius}" /></div>
            <div><div class="prop-label">轮盘半径</div><input id="p-wheel-radius" type="number" min="1" max="60" value="${binding.wheelRadius}" /></div>
          </div>
          <div class="prop-label">取消施法键</div>
          <input id="p-cancel-key" type="text" value="${escapeHtml(binding.cancelKey)}" placeholder="留空表示不启用" />
          <label class="row">
            <span>施法后停止移动</span>
            <span class="switch" id="p-follow" data-on="${binding.followDirection}"></span>
          </label>
          <div class="prop-label">使用方向键控制</div>
          <select id="p-dpad-control">
            <option value="off" ${binding.dpadControl === "off" ? "selected" : ""}>关闭</option>
            <option value="follow" ${binding.dpadControl === "follow" ? "selected" : ""}>跟随方向控制</option>
            <option value="independent" ${binding.dpadControl === "independent" ? "selected" : ""}>独立配置</option>
          </select>
          <div class="prop-label">操作方式</div>
          <select id="p-cast-op">
            <option value="swipe" ${binding.castOpMode === "swipe" ? "selected" : ""}>模拟滑动</option>
            <option value="tap" ${binding.castOpMode === "tap" ? "selected" : ""}>点击控制</option>
          </select>
          <label class="row">
            <span>按下时停止控制轮盘</span>
            <span class="switch" id="p-stop-wheel" data-on="${binding.stopWheelOnPress}"></span>
          </label>
        </div>`);
    }

    if (binding.kind === "dpad" || binding.kind === "left_stick") {
      rows.push(`
        <div class="prop-group">
          <div class="prop-title">方向键</div>
          <div class="grid2">
            ${fourKeyInput("up", "上", binding.keys)}
            ${fourKeyInput("down", "下", binding.keys)}
            ${fourKeyInput("left", "左", binding.keys)}
            ${fourKeyInput("right", "右", binding.keys)}
          </div>
          <div class="prop-label">操作方式</div>
          <select id="p-dir-mode">
            <option value="tap" ${binding.directionMode === "tap" ? "selected" : ""}>点击</option>
            <option value="swipe" ${binding.directionMode === "swipe" ? "selected" : ""}>滑动</option>
          </select>
          <div class="prop-label">轮盘半径 <span id="p-radius-value">${binding.radius}%</span></div>
          <input class="slider" id="p-radius" type="range" min="4" max="40" step="1" value="${binding.radius}" />
        </div>`);
    }

    if (binding.kind === "aim" || binding.kind === "observe" || binding.kind === "view_move") {
      rows.push(`
        <div class="prop-group">
          <div class="prop-title">区域</div>
          <div class="grid2">
            <div><div class="prop-label">X 轴范围(%)</div><input id="p-axis-x" type="number" min="1" max="100" value="${binding.axisX}" /></div>
            <div><div class="prop-label">Y 轴范围(%)</div><input id="p-axis-y" type="number" min="1" max="100" value="${binding.axisY}" /></div>
          </div>
          <div class="prop-label">灵敏度 <span id="p-sens-value">${binding.sensitivity.toFixed(2)}×</span></div>
          <input class="slider" id="p-sens" type="range" min="5" max="500" step="5" value="${Math.round(binding.sensitivity * 100)}" />
          ${
            binding.kind === "aim"
              ? `<label class="row">
                   <span>超出区域自动复位</span>
                   <span class="switch" id="p-reset" data-on="${binding.resetOutside}"></span>
                 </label>`
              : ""
          }
          ${
            binding.kind === "view_move"
              ? `<div class="prop-label">每次移动幅度</div>
                 <input id="p-step" type="number" min="1" max="50" value="${binding.step}" />`
              : ""
          }
        </div>`);
    }

    if (binding.kind === "gravity") {
      rows.push(`
        <div class="prop-group">
          <div class="prop-title">倾斜</div>
          <div class="prop-label">倾斜角度 <span id="p-tilt-value">${binding.tiltDegrees}°</span></div>
          <input class="slider" id="p-tilt" type="range" min="1" max="60" step="1" value="${binding.tiltDegrees}" />
        </div>`);
    }

    if (binding.kind === "scroll" || binding.kind === "zoom") {
      const keys = binding.kind === "scroll" ? binding.scrollKeys : binding.zoomKeys;
      rows.push(`
        <div class="prop-group">
          <div class="prop-title">${binding.kind === "scroll" ? "滚动" : "缩放"}</div>
          <div class="grid2">
            <div><div class="prop-label">第一键</div><input id="p-two-first" type="text" value="${escapeHtml(keys.first)}" /></div>
            <div><div class="prop-label">第二键</div><input id="p-two-second" type="text" value="${escapeHtml(keys.second)}" /></div>
          </div>
          ${
            binding.kind === "scroll"
              ? `<div class="prop-label">滚动幅度</div><input id="p-scroll-step" type="number" min="1" max="100" value="${binding.scrollStep}" />`
              : `<div class="prop-label">缩放幅度</div><input id="p-zoom-amount" type="number" min="1" max="100" value="${binding.zoomAmount}" />`
          }
        </div>`);
    }

    if (binding.kind === "system_key") {
      rows.push(`
        <div class="prop-group">
          <div class="prop-title">Android 按键</div>
          <select id="p-keycode">
            ${KEYCODE_OPTIONS.map(
              (code) =>
                `<option value="${code}" ${binding.keycode === code ? "selected" : ""}>${code.replace("KEYCODE_", "")}</option>`,
            ).join("")}
          </select>
          <div class="prop-label" style="margin-top:8px">输入文字（可选，ASCII，不含空格）</div>
          <input id="p-text" type="text" maxlength="64" placeholder="例如 hello123" value="${escapeHtml(binding.text ?? "")}" />
          <p class="prop-hint">填写后按下此键会通过 adb input text 直接输入这段文字；留空则发送上面的 Android 按键。</p>
        </div>`);
    }

    rows.push(`
      <div class="prop-group">
        <div class="prop-title">位置</div>
        <div class="grid2">
          <div><div class="prop-label">X(%)</div><input id="p-x" type="number" min="0" max="100" step="0.5" value="${binding.x}" /></div>
          <div><div class="prop-label">Y(%)</div><input id="p-y" type="number" min="0" max="100" step="0.5" value="${binding.y}" /></div>
        </div>
        <div class="prop-label">旋转 <span id="p-rotation-value">${binding.rotation}°</span></div>
        <input class="slider" id="p-rotation" type="range" min="0" max="360" step="1" value="${binding.rotation}" />
      </div>
      <button class="danger-btn" id="p-delete">删除按键</button>`);

    return rows.join("");
  };

  const fourKeyInput = (name: keyof FourKeys, label: string, keys: FourKeys): string => `
    <div>
      <div class="prop-label">${label}</div>
      <input data-four="${name}" type="text" value="${escapeHtml(keys[name])}" />
    </div>`;

  /* --------------------------- Prop handlers -------------------------- */

  const attachProps = (binding: KeyBinding | undefined): void => {
    const config = options.config();

    // Scheme-level controls.
    const hints = props.querySelector<HTMLElement>("#p-show-hints");
    hints?.addEventListener("click", async () => {
      await options.commit({ ...config, showHints: !config.showHints }, true);
      hints.dataset.on = String(!config.showHints);
    });

    const opacity = props.querySelector<HTMLInputElement>("#p-opacity");
    opacity?.addEventListener("input", () => {
      const value = Number(opacity.value) / 100;
      const label = props.querySelector<HTMLElement>("#p-opacity-value");
      if (label) label.textContent = `${Math.round(value * 100)}%`;
      // Live preview through the overlay, persisted on release.
      void invoke("notify_overlay", {
        mode: "edit",
        config: { ...config, hintOpacity: value },
      }).catch(() => undefined);
      applyChipOpacity(value);
    });
    opacity?.addEventListener("change", async () => {
      await options.commit(
        { ...config, hintOpacity: Number(opacity.value) / 100 },
        true,
      );
    });

    const sens = props.querySelector<HTMLInputElement>("#p-sens");
    sens?.addEventListener("input", () => {
      const value = Number(sens.value) / 100;
      const label = props.querySelector<HTMLElement>("#p-sens-value");
      if (label) label.textContent = `${value.toFixed(2)}×`;
    });
    sens?.addEventListener("change", async () => {
      const value = Number(sens.value) / 100;
      if (binding && (binding.kind === "aim" || binding.kind === "observe")) {
        await patch({ sensitivity: value });
      } else {
        await options.commit({ ...config, sensitivity: value }, true);
      }
    });

    if (!binding) return;

  props.querySelector<HTMLElement>("#p-bind")?.addEventListener("click", () => {
      setListening(true);
      renderProps();
      // The native hotkey hook would otherwise swallow the key before the
      // webview ever sees it. Wait one frame so the pause takes effect first.
      let armed = false;
      window.setTimeout(() => {
        armed = true;
      }, 60);
      const handler = (event: KeyboardEvent) => {
        if (!armed || event.repeat) {
          event.preventDefault();
          event.stopPropagation();
          return;
        }
        event.preventDefault();
        event.stopPropagation();
        window.removeEventListener("keydown", handler, true);
        setListening(false);
        const name = keyNameFromEvent(event);
        if (name) void patch({ key: name });
        else renderProps();
      };
      window.addEventListener("keydown", handler, true);
    });

    const kind = props.querySelector<HTMLSelectElement>("#p-kind");
    kind?.addEventListener("change", () => {
      void patch({ kind: kind.value as KeyKind });
      renderStage();
    });

    const text = props.querySelector<HTMLInputElement>("#p-text");
    text?.addEventListener("change", () => void patch({ text: text.value.trim() }));

    const trigger = props.querySelector<HTMLSelectElement>("#p-trigger");
    trigger?.addEventListener("change", () =>
      void patch({ trigger: trigger.value as TriggerMode }),
    );

    const count = props.querySelector<HTMLInputElement>("#p-count");
    count?.addEventListener("change", () => void patch({ count: Number(count.value) || 3 }));

    const interval = props.querySelector<HTMLInputElement>("#p-interval");
    interval?.addEventListener("change", () =>
      void patch({ intervalMs: Number(interval.value) || 60 }),
    );

    props.querySelectorAll<HTMLElement>("[data-direction]").forEach((element) => {
      element.addEventListener("click", () =>
        void patch({ direction: element.dataset.direction as SwipeDirection }),
      );
    });

    const distance = props.querySelector<HTMLInputElement>("#p-distance");
    distance?.addEventListener("change", () =>
      void patch({ distance: Number(distance.value) || 18 }),
    );

    const duration = props.querySelector<HTMLInputElement>("#p-duration");
    duration?.addEventListener("change", () =>
      void patch({ durationMs: Number(duration.value) || 180 }),
    );

    const castMode = props.querySelector<HTMLSelectElement>("#p-cast-mode");
    castMode?.addEventListener("change", () =>
      void patch({ castMode: castMode.value as CastMode }),
    );

    const castRadius = props.querySelector<HTMLInputElement>("#p-cast-radius");
    castRadius?.addEventListener("change", () =>
      void patch({ castRadius: Number(castRadius.value) || 12 }),
    );

    const wheelRadius = props.querySelector<HTMLInputElement>("#p-wheel-radius");
    wheelRadius?.addEventListener("change", () =>
      void patch({ wheelRadius: Number(wheelRadius.value) || 20 }),
    );

    const cancelKey = props.querySelector<HTMLInputElement>("#p-cancel-key");
    cancelKey?.addEventListener("change", () =>
      void patch({ cancelKey: cancelKey.value.trim().slice(0, 24) }),
    );

    const follow = props.querySelector<HTMLElement>("#p-follow");
    follow?.addEventListener("click", () => {
      const next = follow.dataset.on !== "true";
      follow.dataset.on = String(next);
      void patch({ followDirection: next });
    });

    const dpadControl = props.querySelector<HTMLSelectElement>("#p-dpad-control");
    dpadControl?.addEventListener("change", () =>
      void patch({ dpadControl: dpadControl.value as DpadControl }),
    );

    const castOp = props.querySelector<HTMLSelectElement>("#p-cast-op");
    castOp?.addEventListener("change", () =>
      void patch({ castOpMode: castOp.value as DirectionMode }),
    );

    const stopWheel = props.querySelector<HTMLElement>("#p-stop-wheel");
    stopWheel?.addEventListener("click", () => {
      const next = stopWheel.dataset.on !== "true";
      stopWheel.dataset.on = String(next);
      void patch({ stopWheelOnPress: next });
    });

    props.querySelectorAll<HTMLInputElement>("[data-four]").forEach((element) => {
      element.addEventListener("change", () => {
        const name = element.dataset.four as keyof FourKeys;
        void patch({ keys: { ...binding.keys, [name]: element.value.trim().slice(0, 24) } });
      });
    });

    const dirMode = props.querySelector<HTMLSelectElement>("#p-dir-mode");
    dirMode?.addEventListener("change", () =>
      void patch({ directionMode: dirMode.value as DirectionMode }),
    );

    const radius = props.querySelector<HTMLInputElement>("#p-radius");
    radius?.addEventListener("input", () => {
      const label = props.querySelector<HTMLElement>("#p-radius-value");
      if (label) label.textContent = `${radius.value}%`;
      void patch({ radius: Number(radius.value) }, false);
    });
    radius?.addEventListener("change", () => void patch({ radius: Number(radius.value) }));

    const axisX = props.querySelector<HTMLInputElement>("#p-axis-x");
    axisX?.addEventListener("change", () => void patch({ axisX: Number(axisX.value) || 60 }));

    const axisY = props.querySelector<HTMLInputElement>("#p-axis-y");
    axisY?.addEventListener("change", () => void patch({ axisY: Number(axisY.value) || 60 }));

    const reset = props.querySelector<HTMLElement>("#p-reset");
    reset?.addEventListener("click", () => {
      const next = reset.dataset.on !== "true";
      reset.dataset.on = String(next);
      void patch({ resetOutside: next });
    });

    const step = props.querySelector<HTMLInputElement>("#p-step");
    step?.addEventListener("change", () => void patch({ step: Number(step.value) || 12 }));

    const tilt = props.querySelector<HTMLInputElement>("#p-tilt");
    tilt?.addEventListener("input", () => {
      const label = props.querySelector<HTMLElement>("#p-tilt-value");
      if (label) label.textContent = `${tilt.value}°`;
      void patch({ tiltDegrees: Number(tilt.value) }, false);
    });
    tilt?.addEventListener("change", () => void patch({ tiltDegrees: Number(tilt.value) }));

    const twoFirst = props.querySelector<HTMLInputElement>("#p-two-first");
    twoFirst?.addEventListener("change", () => {
      const keys =
        binding.kind === "scroll" ? { ...binding.scrollKeys } : { ...binding.zoomKeys };
      keys.first = twoFirst.value.trim().slice(0, 24);
      void patch(binding.kind === "scroll" ? { scrollKeys: keys } : { zoomKeys: keys });
    });

    const twoSecond = props.querySelector<HTMLInputElement>("#p-two-second");
    twoSecond?.addEventListener("change", () => {
      const keys =
        binding.kind === "scroll" ? { ...binding.scrollKeys } : { ...binding.zoomKeys };
      keys.second = twoSecond.value.trim().slice(0, 24);
      void patch(binding.kind === "scroll" ? { scrollKeys: keys } : { zoomKeys: keys });
    });

    const scrollStep = props.querySelector<HTMLInputElement>("#p-scroll-step");
    scrollStep?.addEventListener("change", () =>
      void patch({ scrollStep: Number(scrollStep.value) || 25 }),
    );

    const zoomAmount = props.querySelector<HTMLInputElement>("#p-zoom-amount");
    zoomAmount?.addEventListener("change", () =>
      void patch({ zoomAmount: Number(zoomAmount.value) || 25 }),
    );

    const keycode = props.querySelector<HTMLSelectElement>("#p-keycode");
    keycode?.addEventListener("change", () => void patch({ keycode: keycode.value }));

    const x = props.querySelector<HTMLInputElement>("#p-x");
    x?.addEventListener("change", () => void patch({ x: round(Number(x.value)) }));

    const y = props.querySelector<HTMLInputElement>("#p-y");
    y?.addEventListener("change", () => void patch({ y: round(Number(y.value)) }));

    const rotation = props.querySelector<HTMLInputElement>("#p-rotation");
    rotation?.addEventListener("input", () => {
      const label = props.querySelector<HTMLElement>("#p-rotation-value");
      if (label) label.textContent = `${rotation.value}°`;
      void patch({ rotation: Number(rotation.value) }, false);
    });
    rotation?.addEventListener("change", () =>
      void patch({ rotation: Number(rotation.value) }),
    );

    props.querySelector<HTMLElement>("#p-delete")?.addEventListener("click", () => {
      void deleteBinding(binding.id);
    });
  };

  const applyChipOpacity = (opacity: number): void => {
    stage.querySelectorAll<HTMLElement>("[data-chip]").forEach((chip) => {
      chip.style.opacity = String(opacity);
    });
  };

  /* ------------------------------- Scheme bar ------------------------- */

  const renderSchemeBar = (): void => {
    const config = options.config();
    schemeSelect.innerHTML = config.schemes
      .map(
        (entry) =>
          `<option value="${escapeHtml(entry.id)}" ${entry.id === config.active ? "selected" : ""}>${escapeHtml(
            entry.name || entry.id,
          )}${entry.custom ? "" : "（默认）"}</option>`,
      )
      .join("");
  };

  schemeSelect.addEventListener("change", async () => {
    const config = options.config();
    await options.commit({ ...config, active: schemeSelect.value }, true);
    selection.id = null;
    renderStage();
    renderProps();
  });

  container.querySelector("#km-scheme-new")?.addEventListener("click", async () => {
    const config = options.config();
    const id = `s${Date.now().toString(36)}`;
    await options.commit(
      {
        ...config,
        active: id,
        schemes: [
          ...config.schemes,
          { id, name: `方案 ${config.schemes.length + 1}`, bindings: [], custom: true },
        ],
      },
      true,
    );
    renderSchemeBar();
    selection.id = null;
    renderStage();
    renderProps();
  });

  container.querySelector("#km-scheme-copy")?.addEventListener("click", async () => {
    const config = options.config();
    const current = scheme();
    if (!current) return;
    const id = `s${Date.now().toString(36)}`;
    await options.commit(
      {
        ...config,
        active: id,
        schemes: [
          ...config.schemes,
          {
            id,
            name: `${current.name} 副本`,
            custom: true,
            bindings: current.bindings.map((binding, index) => ({
              ...binding,
              id: `${binding.id}-c${index}`,
            })),
          },
        ],
      },
      true,
    );
    renderSchemeBar();
    selection.id = null;
    renderStage();
    renderProps();
  });

  container.querySelector("#km-scheme-del")?.addEventListener("click", async () => {
    const config = options.config();
    if (config.schemes.length <= 1) return;
    const current = scheme();
    if (!current) return;
    const remaining = config.schemes.filter((entry) => entry.id !== current.id);
    await options.commit({ ...config, active: remaining[0].id, schemes: remaining }, true);
    renderSchemeBar();
    selection.id = null;
    renderStage();
    renderProps();
  });

  container.querySelector("#km-exit")?.addEventListener("click", () => options.exit());

  // Leaving edit mode through a scheme switch / delete / copy while the
  // property panel is still capturing the next key would leave the host hook
  // paused forever; release it on every structural rebuild.
  const releaseCapture = (): void => setListening(false);
  schemeSelect.addEventListener("change", releaseCapture);
  container.querySelector("#km-scheme-new")?.addEventListener("click", releaseCapture);
  container.querySelector("#km-scheme-copy")?.addEventListener("click", releaseCapture);
  container.querySelector("#km-scheme-del")?.addEventListener("click", releaseCapture);

  /* -------------------------------- Boot ------------------------------ */

  renderSchemeBar();
  renderStage();
  renderProps();

  // Keep the canvas in the device's proportions.
  const { width, height } = options.resolution();
  stage.style.aspectRatio = `${Math.max(1, width)} / ${Math.max(1, height)}`;

  // Refresh from the host when the panel edits the map behind our back.
  const onMessage = (event: MessageEvent): void => {
    if (event.data && event.data.type === "keymap-updated") {
      renderSchemeBar();
      renderStage();
      renderProps();
    }
  };
  window.addEventListener("message", onMessage);

  // Esc always leaves the editor, unless a key binding is being captured
  // (Esc may be the key the user wants to assign there). Without this the
  // only exit was the 完成 button, which can be clipped or disappear when
  // the editor DOM is rebuilt.
  const onKeyDown = (event: KeyboardEvent): void => {
    if (event.key === "Escape" && !selection.listening) {
      event.preventDefault();
      options.exit();
    }
  };
  window.addEventListener("keydown", onKeyDown);

  return () => {
    setListening(false);
    window.removeEventListener("message", onMessage);
    window.removeEventListener("keydown", onKeyDown);
    container.innerHTML = "";
  };
}

/* ------------------------------- Layout -------------------------------- */

function layout(): string {
  return `
  <div class="editor">
    <header class="editor-bar">
      <span class="editor-title">键位编辑</span>
      <select id="km-scheme" class="editor-select"></select>
      <button id="km-scheme-new" class="mini" title="新建方案">＋</button>
      <button id="km-scheme-copy" class="mini" title="另存为副本">⧉</button>
      <button id="km-scheme-del" class="mini danger" title="删除方案">${icon("trash", 14)}</button>
      <button id="km-exit" class="mini primary">完成</button>
    </header>
    <div class="editor-body">
      <div class="stage-wrap">
        <div class="stage" id="km-stage"></div>
        <p class="stage-hint">右键画布添加按键 · 拖动摆位 · 选中后可缩放区域</p>
      </div>
      <aside class="props" id="km-props"></aside>
    </div>
  </div>`;
}

/* ------------------------------- Helpers ------------------------------- */

function escapeHtml(value: string): string {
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

function cssEscape(value: string): string {
  return value.replace(/["\\]/g, "\\$&");
}

function labelDirection(direction: SwipeDirection): string {
  switch (direction) {
    case "up":
      return "上";
    case "down":
      return "下";
    case "left":
      return "左";
    default:
      return "右";
  }
}

/** Host keyboard event → the key name the Rust hook reports. */
function keyNameFromEvent(event: KeyboardEvent): string | null {
  const code = event.code;
  if (/^Key[A-Z]$/.test(code)) return code.slice(3);
  if (/^Digit[0-9]$/.test(code)) return code.slice(5);
  if (/^F[0-9]{1,2}$/.test(code)) return code;
  const named: Record<string, string> = {
    Space: "Space",
    Escape: "Escape",
    Enter: "Enter",
    Tab: "Tab",
    Backspace: "Backspace",
    ArrowUp: "Up",
    ArrowDown: "Down",
    ArrowLeft: "Left",
    ArrowRight: "Right",
    ShiftLeft: "ShiftLeft",
    ShiftRight: "ShiftRight",
    ControlLeft: "CtrlLeft",
    ControlRight: "CtrlRight",
    AltLeft: "AltLeft",
    AltRight: "AltRight",
    Minus: "Minus",
    Equal: "Equal",
    Comma: "Comma",
    Period: "Period",
    Slash: "Slash",
    Semicolon: "Semicolon",
    Quote: "Quote",
    Backquote: "Backquote",
    BracketLeft: "BracketLeft",
    BracketRight: "BracketRight",
    Backslash: "Backslash",
    NumpadAdd: "NumpadAdd",
    NumpadSubtract: "NumpadSubtract",
    NumpadMultiply: "NumpadMultiply",
    NumpadDivide: "NumpadDivide",
    NumpadDecimal: "NumpadDecimal",
  };
  if (named[code]) return named[code];
  if (/^Numpad[0-9]$/.test(code)) return code;
  return null;
}

export { KEYCODE_OPTIONS, keyNameFromEvent, errorText };

// SPDX-License-Identifier: MIT
// Copyright (c) 2026 EasyDroid contributors

/**
 * Key overlay: while the emulator runs, mappings are drawn directly on top of
 * the emulator area. Right-click empty space to add one, left-click a button to
 * fire it, drag to reposition.
 */
import { api } from "./api";
import { icon } from "./icons";
import { toast } from "./toast";
import type { AppConfig, KeyBinding } from "./types";

export interface OverlayHooks {
  config: () => AppConfig;
  update: (keyMap: KeyBinding[], persist?: boolean) => void;
  port: () => number;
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
];

let editing: number | null = null;

export function renderKeyOverlay(hooks: OverlayHooks): string {
  const bindings = hooks.config().keyMap;

  const buttons = bindings
    .map((binding, index) => {
      const isEditing = editing === index;
      return `
      <div class="absolute -translate-x-1/2 -translate-y-1/2 group" style="left:${binding.x}%;top:${binding.y}%">
        <button class="key-chip ${isEditing ? "ring-2 ring-accent" : ""}" data-key-fire="${index}" data-key-drag="${index}">
          <span class="font-mono text-[11px] font-semibold">${binding.key}</span>
          <span class="text-[10px] text-zinc-400">${binding.keycode.replace("KEYCODE_", "")}</span>
        </button>
        <button class="key-remove opacity-0 group-hover:opacity-100" data-key-delete="${index}" title="删除">${icon("close", 10)}</button>
      </div>`;
    })
    .join("");

  return `
  <div class="key-overlay" id="key-overlay">
    <div class="key-overlay-hint">
      ${icon("keymap", 13)}
      <span>右键空白处添加按键 · 左键触发 · 拖动可移动</span>
    </div>
    ${buttons}
  </div>`;
}

export function attachKeyOverlay(hooks: OverlayHooks): void {
  const overlay = document.querySelector<HTMLElement>("#key-overlay");
  if (!overlay) return;

  // Right click adds a mapping at that position.
  overlay.addEventListener("contextmenu", (event) => {
    event.preventDefault();
    const rect = overlay.getBoundingClientRect();
    const x = clamp(((event.clientX - rect.left) / rect.width) * 100);
    const y = clamp(((event.clientY - rect.top) / rect.height) * 100);
    const keyMap = [...hooks.config().keyMap];
    editing = keyMap.length;
    keyMap.push({ key: "F9", keycode: "KEYCODE_BACK", x, y });
    hooks.update(keyMap);
    toast("已添加按键，点击按键名可重新绑定");
  });

  overlay.querySelectorAll<HTMLElement>("[data-key-fire]").forEach((element) => {
    element.addEventListener("click", async (event) => {
      event.stopPropagation();
      const index = Number.parseInt(element.dataset.keyFire ?? "", 10);
      const binding = hooks.config().keyMap[index];
      if (!binding) return;
      try {
        await api.sendKey(binding.keycode, hooks.port());
      } catch (error) {
        toast(String(error), "error");
      }
    });
  });

  overlay.querySelectorAll<HTMLElement>("[data-key-delete]").forEach((element) => {
    element.addEventListener("click", (event) => {
      event.stopPropagation();
      const index = Number.parseInt(element.dataset.keyDelete ?? "", 10);
      const keyMap = hooks.config().keyMap.filter((_, position) => position !== index);
      hooks.update(keyMap);
    });
  });

  // Drag to reposition, keeping the mapping inside the window.
  overlay.querySelectorAll<HTMLElement>("[data-key-drag]").forEach((element) => {
    element.addEventListener("pointerdown", (event) => {
      if (event.button !== 0) return;
      const index = Number.parseInt(element.dataset.keyDrag ?? "", 10);
      const rect = overlay.getBoundingClientRect();
      const move = (moveEvent: PointerEvent) => {
        const keyMap = [...hooks.config().keyMap];
        if (!keyMap[index]) return;
        keyMap[index].x = clamp(((moveEvent.clientX - rect.left) / rect.width) * 100);
        keyMap[index].y = clamp(((moveEvent.clientY - rect.top) / rect.height) * 100);
        hooks.update(keyMap, false);
      };
      const up = () => {
        window.removeEventListener("pointermove", move);
        window.removeEventListener("pointerup", up);
        hooks.update(hooks.config().keyMap, true);
      };
      window.addEventListener("pointermove", move);
      window.addEventListener("pointerup", up);
    });
  });
}

function clamp(value: number): number {
  return Math.min(96, Math.max(4, value));
}

export { KEYCODE_OPTIONS };

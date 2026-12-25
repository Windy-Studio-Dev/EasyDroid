// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 EasyDroid contributors

/**
 * Small adapter around the official Fluent 2 and Material 3 web components.
 * The rendered markup follows the active visual style; every control is a
 * finished library component, not a hand-styled imitation.
 */
import "@fluentui/web-components/button.js";
import "@fluentui/web-components/switch.js";
import "@fluentui/web-components/text-input.js";
import "@fluentui/web-components/dropdown.js";
import "@fluentui/web-components/option.js";
import "@fluentui/web-components/tab.js";
import "@fluentui/web-components/tablist.js";
import "@material/web/button/filled-button.js";
import "@material/web/button/text-button.js";
import "@material/web/button/outlined-button.js";
import "@material/web/switch/switch.js";
import "@material/web/textfield/outlined-text-field.js";
import "@material/web/select/outlined-select.js";
import "@material/web/select/select-option.js";
import "@material/web/tabs/tabs.js";
import "@material/web/tabs/primary-tab.js";
import "simple-liquid-glass/web-component";

import { icon, type IconName } from "./icons";
import { escapeHtml as esc } from "./toast";

export type KitStyle = "material" | "fluent" | "liquid";

export function kitStyle(): KitStyle {
  const style = document.documentElement.dataset.style;
  return style === "fluent" || style === "liquid" ? style : "material";
}

function fluent(): boolean {
  return kitStyle() === "fluent";
}

/** Bare icon markup (no library slot semantics). */
export function uiIcon(name: IconName, size = 16): string {
  return `<span class="ui-ico" aria-hidden="true">${icon(name, size)}</span>`;
}

/** Icon placed in the right library slot: Fluent uses `start`, Material `icon`. */
function uiSlotIcon(name: IconName, size: number): string {
  return `<span slot="${fluent() ? "start" : "icon"}" class="ui-ico" aria-hidden="true">${icon(name, size)}</span>`;
}

export function uiButton(o: {
  id?: string;
  label?: string;
  icon?: IconName;
  iconSize?: number;
  variant?: "primary" | "subtle" | "outline";
  className?: string;
  title?: string;
  attrs?: string;
  disabled?: boolean;
}): string {
  const variant = o.variant ?? "subtle";
  const cls = ["ui-btn", `ui-btn-${variant}`, o.className ?? ""].filter(Boolean).join(" ");
  const id = o.id ? `id="${esc(o.id)}"` : "";
  const label = o.label ? `<span class="ui-btn-label">${esc(o.label)}</span>` : "";
  const ico = o.icon ? uiSlotIcon(o.icon, o.iconSize ?? 16) : "";
  const extra = `${o.attrs ?? ""} ${o.disabled ? "disabled" : ""} ${o.title ? `title="${esc(o.title)}"` : ""} aria-label="${esc(o.title ?? o.label ?? "")}"`.trim();
  if (fluent()) {
    const appearance = variant === "primary" ? "primary" : variant === "outline" ? "outline" : "subtle";
    return `<fluent-button ${id} class="${cls}" appearance="${appearance}" ${extra}>${ico}${label}</fluent-button>`;
  }
  const tag = variant === "primary" ? "md-filled-button" : variant === "outline" ? "md-outlined-button" : "md-text-button";
  return `<${tag} ${id} class="${cls}" ${extra}>${ico}${label}</${tag}>`;
}

/** Style-aware switch. Fluent uses `checked`, Material uses `selected`. */
export function uiSwitch(attrs: string, checked: boolean, extraClass = ""): string {
  if (fluent()) {
    return `<fluent-switch class="ui-switch ${extraClass}" ${attrs} ${checked ? "checked" : ""}></fluent-switch>`;
  }
  return `<md-switch class="ui-switch ${extraClass}" ${attrs} ${checked ? "selected" : ""}></md-switch>`;
}

export function switchValue(el: HTMLElement): boolean {
  const anyEl = el as unknown as { checked?: boolean; selected?: boolean };
  return Boolean(anyEl.checked ?? anyEl.selected);
}

/** Inner option markup for a library select (used by dynamic instance lists). */
export function uiSelectOptions(options: Array<[string, string]>, value: string): string {
  if (fluent()) {
    return options
      .map(
        ([v, label]) =>
          `<fluent-option value="${esc(v)}" ${v === value ? "selected" : ""}>${esc(label)}</fluent-option>`,
      )
      .join("");
  }
  return options
    .map(
      ([v, label]) =>
        `<md-select-option value="${esc(v)}" ${v === value ? "selected" : ""}><div slot="headline">${esc(label)}</div></md-select-option>`,
    )
    .join("");
}

/** Style-aware select. Options are [value, label] pairs. */
export function uiSelect(o: {
  attrs: string;
  value: string;
  options: Array<[string, string]>;
  label?: string;
  className?: string;
}): string {
  const cls = `ui-select ${o.className ?? ""}`;
  if (fluent()) {
    return `<fluent-dropdown class="${cls}" ${o.attrs} value="${esc(o.value)}" appearance="outline">${uiSelectOptions(o.options, o.value)}</fluent-dropdown>`;
  }
  return `<md-outlined-select class="${cls}" ${o.attrs} value="${esc(o.value)}" label="${esc(o.label ?? "")}">${uiSelectOptions(o.options, o.value)}</md-outlined-select>`;
}

export function uiTextInput(o: {
  attrs: string;
  value: string;
  placeholder?: string;
  label?: string;
  className?: string;
  type?: string;
}): string {
  const cls = `ui-input ${o.className ?? ""}`;
  if (fluent()) {
    return `<fluent-text-input class="${cls}" ${o.attrs} value="${esc(o.value)}" placeholder="${esc(o.placeholder ?? "")}"></fluent-text-input>`;
  }
  return `<md-outlined-text-field class="${cls}" ${o.attrs} value="${esc(o.value)}" label="${esc(o.label ?? o.placeholder ?? "")}"></md-outlined-text-field>`;
}

/** Segmented-like row made from library buttons; keeps data-segmented semantics. */
export function uiSegments(
  group: string,
  options: Array<{ value: string; label: string }>,
  current: string,
  className = "",
): string {
  const items = options
    .map((o) =>
      uiButton({
        label: o.label,
        variant: o.value === current ? "primary" : "subtle",
        className: `ui-segment ${o.value === current ? "is-active" : ""}`,
        attrs: `data-segmented="${esc(group)}" data-value="${esc(o.value)}"`,
      }),
    )
    .join("");
  return `<div class="ui-segments ${className}">${items}</div>`;
}

export function uiTabStrip(
  items: Array<{ id: string; label: string; icon?: IconName }>,
  activeId: string,
  dataAttr: string,
  className = "",
): string {
  if (fluent()) {
    const tabs = items
      .map(
        (item) =>
          `<fluent-tab id="ui-tab-${esc(item.id)}" data-${esc(dataAttr)}="${esc(item.id)}" class="ui-tab ${item.id === activeId ? "is-active" : ""}">${item.icon ? uiIcon(item.icon, 16) : ""}${esc(item.label)}</fluent-tab>`,
      )
      .join("");
    return `<fluent-tablist class="ui-tablist ${className}" activeid="ui-tab-${esc(activeId)}">${tabs}</fluent-tablist>`;
  }
  const tabs = items
    .map(
      (item) =>
        `<md-primary-tab class="ui-tab ${item.id === activeId ? "is-active" : ""}" data-${esc(dataAttr)}="${esc(item.id)}" ${item.id === activeId ? "active" : ""}>${item.icon ? uiIcon(item.icon, 16) : ""}${esc(item.label)}</md-primary-tab>`,
    )
    .join("");
  return `<md-tabs class="ui-tablist ${className}">${tabs}</md-tabs>`;
}

/** Wrap a surface with the Liquid Glass web component when that theme is active. */
export function uiGlass(html: string, className = "", attrs = ""): string {
  if (kitStyle() === "liquid") {
    return `<liquid-glass class="liquid-surface ${className}" radius="22" frost="0.16" ${attrs}>${html}</liquid-glass>`;
  }
  return `<div class="${className}" ${attrs}>${html}</div>`;
}

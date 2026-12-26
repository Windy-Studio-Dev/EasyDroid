// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 EasyDroid contributors

/**
 * Thin adapter over the official component libraries. Every interactive
 * control the desktop shell renders comes from one of these packages:
 *
 *   • @material/web 2.5.0 — Material 3 web components (Google, Apache-2.0)
 *   • @fluentui/web-components 3.3.0 — Fluent 2 web components (Microsoft, MIT)
 *   • simple-liquid-glass 6.0.0 — <liquid-glass> surface (MIT)
 *
 * We only write layout glue in design.css. Buttons, chips, text fields,
 * selects, switches and dialogs are library elements styled by their own
 * shadow CSS + official design tokens.
 */
import "@fluentui/web-components/button.js";
import "@fluentui/web-components/switch.js";
import "@fluentui/web-components/text-input.js";
import "@fluentui/web-components/dropdown.js";
import "@fluentui/web-components/option.js";
import "@fluentui/web-components/tab.js";
import "@fluentui/web-components/tablist.js";
import "@material/web/button/filled-button.js";
import "@material/web/button/filled-tonal-button.js";
import "@material/web/button/text-button.js";
import "@material/web/button/outlined-button.js";
import "@material/web/iconbutton/icon-button.js";
import "@material/web/switch/switch.js";
import "@material/web/textfield/outlined-text-field.js";
import "@material/web/select/outlined-select.js";
import "@material/web/select/select-option.js";
import "@material/web/tabs/tabs.js";
import "@material/web/tabs/primary-tab.js";
import "@material/web/chips/filter-chip.js";
import "@material/web/chips/chip-set.js";
import "@material/web/labs/segmentedbuttonset/outlined-segmented-button-set.js";
import "@material/web/labs/segmentedbutton/outlined-segmented-button.js";
import "@material/web/labs/card/elevated-card.js";
import "@material/web/labs/card/outlined-card.js";
import "@material/web/list/list.js";
import "@material/web/list/list-item.js";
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

/**
 * Style-aware button built from the official button components.
 * Fluent: fluent-button. Material: md-filled/tonal/outlined/text-button,
 * md-icon-button for icon-only.
 */
export function uiButton(o: {
  id?: string;
  label?: string;
  icon?: IconName;
  iconSize?: number;
  variant?: "primary" | "subtle" | "outline" | "tonal" | "danger";
  className?: string;
  title?: string;
  attrs?: string;
  disabled?: boolean;
  iconOnly?: boolean;
}): string {
  const variant = o.variant ?? "subtle";
  const iconOnly = o.iconOnly === true || (!o.label && Boolean(o.icon));
  const cls = ["ui-btn", `ui-btn-${variant}`, iconOnly ? "ui-btn-icon" : "", o.className ?? ""]
    .filter(Boolean)
    .join(" ");
  const id = o.id ? `id="${esc(o.id)}"` : "";
  const aria = o.title ?? o.label ?? "";
  const title = o.title ? `title="${esc(o.title)}"` : "";
  const extra = [o.attrs ?? "", o.disabled ? "disabled" : "", title, aria ? `aria-label="${esc(aria)}"` : ""]
    .filter(Boolean)
    .join(" ");
  const ico = o.icon ? uiSlotIcon(o.icon, o.iconSize ?? 16) : "";
  const label = o.label ? `<span class="ui-btn-label">${esc(o.label)}</span>` : "";
  const small = o.className?.includes("ed-btn--sm");
  const large = o.className?.includes("ed-btn--lg");

  if (fluent()) {
    const appearance = variant === "primary" ? "primary" : variant === "outline" || variant === "danger" ? "outline" : "subtle";
    const size = small ? ` size="small"` : large ? ` size="large"` : "";
    return `<fluent-button ${id} class="${cls}" appearance="${appearance}"${size} ${extra}>${ico}${label}</fluent-button>`;
  }

  if (iconOnly) {
    // md-icon-button's default slot is the icon (not `slot="icon"`).
    return `<md-icon-button ${id} class="${cls}" ${extra}>${o.icon ? `<span class="ui-ico" aria-hidden="true">${icon(o.icon, o.iconSize ?? 20)}</span>` : ""}</md-icon-button>`;
  }

  const tag =
    variant === "primary"
      ? "md-filled-button"
      : variant === "tonal"
        ? "md-filled-tonal-button"
        : variant === "outline" || variant === "danger"
          ? "md-outlined-button"
          : "md-text-button";
  return `<${tag} ${id} class="${cls}" ${extra}>${ico}${label}</${tag}>`;
}

/** Official switch. Fluent uses `checked`, Material uses `selected`. */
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

/** Inner option markup for a Material select (used by dynamic instance lists). */
export function uiSelectOptions(options: Array<[string, string]>, value: string): string {
  return options
    .map(
      ([v, label]) =>
        `<md-select-option value="${esc(v)}" ${v === value ? "selected" : ""}><div slot="headline">${esc(label)}</div></md-select-option>`,
    )
    .join("");
}

/** Style-aware select. Options are [value, label] pairs. (@material/web) */
export function uiSelect(o: {
  attrs: string;
  value: string;
  options: Array<[string, string]>;
  label?: string;
  className?: string;
}): string {
  const cls = `ui-select ${o.className ?? ""}`;
  return `<md-outlined-select class="${cls}" ${o.attrs} value="${esc(o.value)}" label="${esc(o.label ?? "")}">${uiSelectOptions(o.options, o.value)}</md-outlined-select>`;
}

/** Official text field. Fluent: fluent-text-input, otherwise md-outlined-text-field. */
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
  return `<md-outlined-text-field class="${cls}" ${o.attrs} type="${esc(o.type ?? "text")}" value="${esc(o.value)}" label="${esc(o.label ?? o.placeholder ?? "")}"></md-outlined-text-field>`;
}

/**
 * Segmented choice built from Material 3's official outlined segmented
 * button set. Existing handlers listen for [data-segmented] + data-value.
 */
export function uiSegments(
  group: string,
  options: Array<{ value: string; label: string }>,
  current: string,
  className = "",
): string {
  const items = options
    .map(
      (o) =>
        `<md-outlined-segmented-button label="${esc(o.label)}" class="ui-segment ${o.value === current ? "is-active" : ""}" data-segmented="${esc(group)}" data-value="${esc(o.value)}" ${o.value === current ? "selected" : ""}></md-outlined-segmented-button>`,
    )
    .join("");
  return `<md-outlined-segmented-button-set class="ui-segments ${className}" role="group">${items}</md-outlined-segmented-button-set>`;
}

/** Tab strip built from official tabs. */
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

/**
 * Official liquid-glass surface (simple-liquid-glass web component). Used for
 * the device hero and the settings sheet. The element needs a size; CSS gives
 * it one via the layout class.
 */
export function uiGlass(html: string, className = "", attrs = ""): string {
  return `<liquid-glass class="ui-liquid ${className}" radius="28" frost="0.16" saturation="150" ${attrs}>${html}</liquid-glass>`;
}

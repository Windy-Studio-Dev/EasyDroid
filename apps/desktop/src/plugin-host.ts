// SPDX-License-Identifier: GPL-2.0-or-later
// Copyright (c) 2026 EasyDroid contributors

import { invoke } from "@tauri-apps/api/core";
import type { InstalledPlugin, PluginSession } from "./types";

export type PluginLevel = "info" | "warn" | "error";

export interface PluginApi {
  readonly pluginId: string;
  readonly permissions: string[];
  readonly apiVersion: number;
  invoke<T = unknown>(command: string, args?: Record<string, unknown>): Promise<T>;
  log(...parts: unknown[]): void;
  notify(message: string, level?: PluginLevel): void;
}

export interface PluginHooks {
  log(line: string): void;
  notify(message: string, level?: PluginLevel): void;
}

export interface PluginHandle {
  plugin: InstalledPlugin;
  deactivate(): void;
}

type Cleanup = void | (() => void);
type Activate = (api: PluginApi) => Cleanup | Promise<Cleanup>;

/** Loads an enabled plugin's entry module in the app webview.
 *
 * Plugins are trusted local code: the runtime isolates capability tokens and
 * enforces permissions in Rust, but the JavaScript shares the DOM with the
 * app. A sandboxed execution model is tracked in docs/plugins.md.
 */
export async function launchPlugin(
  id: string,
  hooks: PluginHooks,
): Promise<PluginHandle> {
  const session = await invoke<PluginSession>("plugin_session", { id });

  const style = document.createElement("style");
  style.dataset.easydroidPlugin = id;
  if (session.styleSource) {
    style.textContent = session.styleSource;
    document.head.append(style);
  }

  const pluginApi: PluginApi = {
    pluginId: session.plugin.manifest.id,
    permissions: session.permissions,
    apiVersion: session.apiVersion,
    invoke: <T,>(command: string, args?: Record<string, unknown>) =>
      invoke<T>("plugin_call", {
        token: session.token,
        command,
        args: args ?? null,
      }),
    log: (...parts: unknown[]) => {
      hooks.log(`[${session.plugin.manifest.id}] ${parts.map(String).join(" ")}`);
    },
    notify: (message: string, level: PluginLevel = "info") => hooks.notify(message, level),
  };

  const blob = new Blob([session.entrySource], { type: "text/javascript" });
  const url = URL.createObjectURL(blob);
  let cleanup: (() => void) | undefined;
  try {
    const module = (await import(/* @vite-ignore */ url)) as {
      default?: Activate;
      activate?: Activate;
    };
    const activate = module.default ?? module.activate;
    if (typeof activate !== "function") {
      throw new Error(
        "plugin entry must export default activate(api) or export function activate(api)",
      );
    }
    const result = await activate(pluginApi);
    if (typeof result === "function") cleanup = result;
  } finally {
    URL.revokeObjectURL(url);
  }

  hooks.log(`[${session.plugin.manifest.id}] activated (API v${session.apiVersion})`);

  return {
    plugin: session.plugin,
    deactivate: () => {
      try {
        cleanup?.();
      } finally {
        style.remove();
      }
    },
  };
}
// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 EasyDroid contributors

/**
 * ADB Shell — a small built-in plugin that exposes device status while the
 * emulator runs. It demonstrates the plugin API: `api.invoke` calls host
 * commands, gated by the permissions declared in plugin.json.
 */
export default function activate(api) {
  api.log("ADB Shell ready", `permissions=${api.permissions.join(",")}`);

  const panel = document.createElement("div");
  panel.className = "easydroid-plugin-panel";
  panel.textContent = "ADB Shell 已就绪";

  return () => {
    panel.remove();
    api.log("ADB Shell stopped");
  };
}

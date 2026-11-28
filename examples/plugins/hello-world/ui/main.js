// SPDX-License-Identifier: GPL-2.0-or-later
// Copyright (c) 2026 EasyDroid contributors
//
// Example EasyDroid plugin. The default export receives a capability-scoped
// API and may return a cleanup function.

export default function activate(api) {
  const card = document.createElement("section");
  card.className = "card hello-plugin";

  const title = document.createElement("h2");
  title.textContent = "Hello from a plugin";
  card.append(title);

  const permissions = document.createElement("p");
  permissions.className = "hint";
  permissions.textContent =
    `Plugin ${api.pluginId} · API v${api.apiVersion} · permissions: ` +
    (api.permissions.length ? api.permissions.join(", ") : "none");
  card.append(permissions);

  const result = document.createElement("p");
  result.className = "mono muted";
  result.textContent = "Querying emulator status…";
  card.append(result);

  const button = document.createElement("button");
  button.className = "ghost small";
  button.textContent = "Read emulator status";
  button.addEventListener("click", async () => {
    try {
      const status = await api.invoke("emulator.status");
      result.textContent = status.running
        ? `Running, pid ${status.pid ?? "unknown"}`
        : "Emulator is stopped";
      api.log("status:", status);
    } catch (error) {
      result.textContent = `Status call failed: ${String(error)}`;
      api.notify("The example plugin could not read the status", "warn");
    }
  });
  card.append(button);

  const host = document.querySelector(".main");
  if (host) {
    host.prepend(card);
  } else {
    api.log("no .main container found; plugin UI not mounted");
  }

  api.log("activated; API calls are permission-checked in Rust");
  api.notify("Hello EasyDroid plugin activated");

  return () => {
    card.remove();
    api.log("deactivated");
  };
}
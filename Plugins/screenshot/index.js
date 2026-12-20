// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 EasyDroid contributors

/**
 * Screenshot — captures the emulator framebuffer and writes it next to the
 * other app data. Kept intentionally small so it doubles as a plugin example.
 */
export default function activate(api) {
  api.log("截图工具已加载");

  const button = document.createElement("button");
  button.type = "button";
  button.className = "easydroid-plugin-button";
  button.textContent = "截图";
  button.addEventListener("click", async () => {
    try {
      await api.invoke("screenshot");
      api.notify("截图已保存", "info");
    } catch (error) {
      api.notify(`截图失败：${error}`, "error");
    }
  });

  document.body.appendChild(button);

  return () => {
    button.remove();
    api.log("截图工具已卸载");
  };
}

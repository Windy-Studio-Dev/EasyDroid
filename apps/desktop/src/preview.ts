// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 EasyDroid contributors

/**
 * Browser preview harness.
 *
 * The real app talks to the Rust side through Tauri IPC. Opening the Vite dev
 * server in a normal browser normally shows only "requires the desktop app".
 * With `?preview=1` this module installs a small in-memory backend so designers
 * and reviewers can inspect every screen (and click through it) without
 * building the whole Rust app.
 *
 * It is *only* installed for the preview query parameter and only when the
 * Tauri runtime is absent, so it can never shadow real IPC.
 */

import type { AppInfo, InstanceInfo, PluginCatalog } from "./types";

const params = () => new URLSearchParams(location.search);

/**
 * Cached at first call: the mock installs `__TAURI_INTERNALS__`, so a second
 * check would otherwise decide we are inside the real app.
 */
let previewMode: boolean | null = null;

/** True when the page is opened in a plain browser with `?preview=1`. */
export function isPreview(): boolean {
  if (previewMode === null) {
    previewMode = params().has("preview") && !("__TAURI_INTERNALS__" in window);
  }
  return previewMode;
}

export function previewParam(name: string, fallback = ""): string {
  return isPreview() ? (params().get(name) ?? fallback) : fallback;
}

function previewInfo(): AppInfo {
  const keyMap = {
    active: "default",
    schemes: [{ id: "default", name: "Default", bindings: [], custom: false }],
    showHints: true,
    hintOpacity: 0.85,
    sensitivity: 1,
    device: "keyboard_mouse" as const,
    updatedAt: null,
  };
  return {
    appVersion: "0.2.0-alpha",
    os: "windows",
    arch: "x86_64",
    dirs: {
      root: "D:\\EasyDroid",
      config: "D:\\EasyDroid\\config",
      plugins: "D:\\EasyDroid\\plugins",
      images: "D:\\EasyDroid\\images",
      logs: "D:\\EasyDroid\\logs",
      reports: "D:\\EasyDroid\\reports",
      translation: "D:\\EasyDroid\\translation",
      qemu: "D:\\EasyDroid\\runtime",
    },
    config: {
      ramMb: 4096,
      cpuCores: 6,
      resolution: { width: 1280, height: 720, dpi: 320 },
      renderer: "vulkan",
      accel: "whpx",
      adbPort: 5555,
      adbEnabled: true,
      headless: false,
      qemuPath: "D:\\EasyDroid\\runtime\\crosvm.exe",
      imageDir: "D:\\EasyDroid\\images\\android-12",
      extraQemuArgs: [],
      keyMap,
      storage: { userDataMb: 8192, cacheMb: 512 },
      androidApi: 31,
    },
    emulator: { running: false, pid: null, logPath: null, serialLogPath: null },
    plugins: {
      plugins: [],
      broken: [],
      warnings: [],
    },
    environment: {
      qemuPath: "D:\\EasyDroid\\runtime\\crosvm.exe",
      qemuPresent: true,
      qemuVersion: "crosvm 0.1 (preview)",
      whpxLibraryPresent: true,
      systemImagePresent: true,
      translationLayerDir: "D:\\EasyDroid\\translation",
      translationLayerFiles: 12,
      adbPort: 5555,
      adb: {
        path: "D:\\EasyDroid\\runtime\\adb.exe",
        present: true,
        serial: "127.0.0.1:5555",
        deviceOnline: false,
      },
      proxy: null,
      cpuVendor: "amd",
    },
    warnings: [],
  };
}

function previewInstances(): InstanceInfo[] {
  return [
    {
      id: "default",
      label: "Primary",
      backend: "crosvm",
      running: false,
      pid: null,
      active: true,
      logPath: null,
      serialLogPath: null,
    },
  ];
}

function previewLog(): string {
  return [
    "[19:04:02] crosvm 0.1 (preview) starting",
    "[19:04:02] loading Android 12 system image (API 31)",
    "[19:04:03] cpu: 6 cores · memory: 4096 MiB · storage: 8192 MiB",
    "[19:04:03] display: 1280x720 @ 320 dpi, gfxstream (blit)",
    "[19:04:04] virtio-gpu: initialized",
    "[19:04:04] net: adb port forwarded to 127.0.0.1:5555",
    "[19:04:05] guest: boot complete, sys.boot_completed=1",
  ].join("\n");
}

/** Install the fake Tauri internals. Call once before boot(). */
export function installPreviewMock(): void {
  if ("__TAURI_INTERNALS__" in window) return;
  const info = previewInfo();
  const instances = previewInstances();
  // Simulated boot: the preview's Start button goes through the exact same
  // UI flow as the real app (boot progress screen → reveal), with the
  // milestones produced on a timer instead of by the guest boot script.
  let running = false;
  let bootStartedAt = 0;
  const previewLogPath = "D:\\EasyDroid\\logs\\crosvm.log";

  const invoke = async (cmd: string, args: Record<string, unknown> = {}): Promise<unknown> => {
    switch (cmd) {
      case "app_info":
      case "refresh_environment":
        return structuredClone(info);
      case "memory_limits":
        return {
          minMb: 1024,
          maxMb: 16384,
          stepMb: 512,
          defaultMb: 4096,
          presetsMb: [2048, 4096, 8192, 16384],
          hostPhysicalMb: 32768,
        };
      case "storage_info":
        return {
          filesystemMb: 8192,
          fileMb: 8192,
          requestedMb: 8192,
          willGrow: false,
          shrinkIgnored: false,
        };
      case "boot_progress":
        if (!running) return { running: false, done: false, percent: 0, stage: "" };
        {
          const elapsed = (Date.now() - bootStartedAt) / 1000;
          const steps: Array<[number, string, number]> = [
            [0, "vm", 5],
            [0.8, "adb", 45],
            [1.6, "services", 65],
            [2.6, "launcher", 85],
            [3.6, "desktop", 95],
            [4.4, "done", 100],
          ];
          let step = steps[0];
          for (const item of steps) if (elapsed >= item[0]) step = item;
          return { running: true, done: step[1] === "done", percent: step[2], stage: step[1] };
        }
      case "start_emulator":
        running = true;
        bootStartedAt = Date.now();
        info.emulator = { running: true, pid: 4242, logPath: previewLogPath, serialLogPath: previewLogPath };
        return {
          pid: 4242,
          command: "crosvm.exe (preview)",
          logPath: previewLogPath,
          serialLogPath: previewLogPath,
          status: structuredClone(info.emulator),
          displayDevice: "virtio-gpu (preview)",
          gpuAccelerated: true,
        };
      case "stop_emulator":
        running = false;
        info.emulator = { running: false, pid: null, logPath: null, serialLogPath: null };
        return structuredClone(info.emulator);
      case "embed_emulator_window":
      case "resize_emulator_window":
        return { attached: true, width: 1280, height: 720 };
      case "emulator_embedded_state":
        return false;
      case "detach_emulator_window":
      case "set_emulator_visible":
        return undefined;
      case "save_config": {
        info.config = args.config as typeof info.config;
        return structuredClone(info.config);
      }
      case "list_emulator_instances":
        return structuredClone(instances);
      case "data_location":
        return {
          root: info.dirs.root,
          defaultRoot: info.dirs.root,
          relocated: false,
          freeMb: 182_400,
        };
      case "check_virtualization":
        return {
          cpuVirtualization: true,
          whpxLibrary: true,
          hypervisorPlatform: true,
          hyperV: true,
          hypervisorLaunchAuto: true,
          ready: true,
          problems: [],
          rebootRequired: false,
        };
      case "check_for_update":
        return null;
      case "emulator_status":
        return structuredClone(info.emulator);
      case "tail_log":
        return {
          path: "D:\\EasyDroid\\logs\\crosvm.log",
          content: previewLog(),
          truncated: false,
          lineCount: 7,
          totalBytes: 620,
        };
      case "list_plugins":
        return structuredClone(info.plugins as PluginCatalog);
      case "set_plugin_enabled": {
        const plugin = info.plugins.plugins.find((p) => p.manifest.id === args.id);
        if (plugin) plugin.enabled = Boolean(args.enabled);
        return structuredClone(info.plugins);
      }
      case "remove_plugin":
        info.plugins.plugins = info.plugins.plugins.filter((p) => p.manifest.id !== args.id);
        return structuredClone(info.plugins);
      case "plugin:event|listen":
        return 1;
      case "plugin:event|unlisten":
        return null;
      default:
        return null;
    }
  };

  (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = {
    invoke,
    transformCallback: () => 1,
    metadata: { currentWindow: { label: "main" }, currentWebview: { label: "main" } },
    convertFileSrc: (path: string) => path,
  };
  (window as unknown as Record<string, unknown>).__TAURI_EVENT_PLUGIN_INTERNALS__ = {
    unregisterListener: () => undefined,
  };
}

# Architecture

EasyDroid is a cross-platform-oriented Android emulator stack. The first target
is Windows x86_64, combining QEMU/WHPX as the virtual machine, ANGLE as the
OpenGL ES renderer, a LineageOS guest, and a Rust + Tauri desktop shell. The
accelerator, renderer, and host layer are kept replaceable so additional hosts
can be supported later. An optional proprietary ARM translation layer is
installed separately.

> Status: the shell, plugin runtime, native report analyzer, patch schema and
> in-app component installer are implemented. The QEMU/ANGLE/LineageOS boot
> path is being brought up and is intentionally marked experimental.

## Components

```mermaid
flowchart LR
  subgraph Desktop["Desktop shell · Rust + Tauri"]
    UI["TypeScript UI"]
    HOST["Rust host<br/>config · plugin grants · process control"]
  end

  subgraph Runtime["Runtime"]
    QEMU["QEMU<br/>WHPX (current) / replaceable accelerator"]
    ANGLE["ANGLE<br/>EGL / GLES"]
  end

  subgraph Guest["Guest"]
    IMAGES["LineageOS images<br/>system · vendor · userdata"]
    APPS["Android apps"]
  end

  REPORT["Rust report analyzer"]
  PLUGINS["Plugins (MIT)"]
  LAYER["libhoudini / libndk<br/>proprietary, opt-in"]

  UI -->|IPC| HOST
  HOST --> QEMU
  HOST --> REPORT
  HOST -.-> PLUGINS
  QEMU --> ANGLE
  QEMU --> IMAGES
  IMAGES --> APPS
  HOST -.-> LAYER
```

- **Frontend** (`apps/desktop`): vanilla TypeScript, no UI framework. Tauri 2.
- **Core** (`crates/easydroid-core`): paths, config, QEMU launch spec and
  process control.
- **Plugin host** (`crates/easydroid-plugin`): manifest validation, discovery,
  enable state, staged installation, safe asset resolution.
- **Reports** (`crates/easydroid-reports`): native log/tombstone parsing,
  redaction, classification, Markdown/JSON output.
- **Translation installer** (`crates/easydroid-translation`): hashes, ZIP
  allow-list extraction, staged install and manifest.
- **External artifacts**: QEMU (GPL), ANGLE (BSD-like), LineageOS images, and
  optionally libhoudini/libndk (proprietary, never in this repository).

## Data directory

Everything mutable lives under `%LOCALAPPDATA%\EasyDroid` by default. The images
alone are several gigabytes, so the location is movable:

1. `EASYDROID_DATA_DIR` — per-process override (also used by tests);
2. a 16-byte pointer file at the default location,
   `%LOCALAPPDATA%\EasyDroid\location.txt`, holding the real path — written by
   **Settings → 存储位置 → 迁移数据目录**;
3. the default location.

The pointer file is separate from `config.json` on purpose: the config lives
*inside* the data directory, so it cannot record where that directory is. A stale
pointer (moved or removed drive) is ignored, so a broken relocation falls back to
the default instead of bricking the app.

```text
config.json          user configuration (camelCase JSON)
images/              system.img, vendor.img, userdata.img, kernel, initrd.img
qemu/                optional portable qemu-system-x86_64.exe
emulator/            downloaded Android Emulator package
sdk/                 generated launcher layout (platform-tools/, system-images/)
avd/                 generated AVD definition (EasyDroid.ini + EasyDroid.avd/)
scrcpy/              downloaded scrcpy release (scrcpy.exe + server + adb)
plugins/<id>/        plugin.json + ui/... + state.json in the plugins root
logs/                qemu-<stamp>.log and serial-<stamp>.log
reports/             capture-*.log, report-<stamp>/{report.json,report.md}
translation/         optional houdini/ or libndk/ trees with manifest.json
```

`EASYDROID_AVD_HOME` moves only the AVD (and its multi-gigabyte userdata image)
to another volume; the launcher aborts with *"Not enough space to create
userdata partition"* when that volume is short of roughly 7 GiB, and the app
checks this before starting so the user sees an actionable message instead.

## Emulator launch

`build_launch_spec` validates configuration and emits an argv array (never a
shell string). There are **two backends with different option languages**, and
mixing them is what made the emulator fail to start:

| Backend | Program | Options |
| --- | --- | --- |
| Android Emulator (default) | `emulator/qemu/<triple>/qemu-system-x86_64-headless.exe` | `-sysdir`, `-system`, `-vendor`, `-kernel`, `-ramdisk`, `-data`, `-datadir`, `-accel on\|off\|auto` |
| Standalone QEMU (fallback) | `qemu-system-x86_64.exe` | `-machine`, `-smp`, `-m`, `-display`, `-drive`, `-accel whpx`, `-L` |

The emulator backend rejects `-machine`/`-smp`/`-m`/`-display`, so those are
never emitted to it. `AppPaths::qemu_binary()` prefers the emulator package's
QEMU fork because upstream QEMU aborts under WHPX with
`Unexpected VP exit code 4`; see [`../emulator/README.md`](../emulator/README.md).

Details that are easy to get wrong:

- The display adapter is **probed**, not assumed. `probe_display_caps` runs
  `-device help` and `DisplayCaps::pick` falls back from `virtio-vga-gl` to
  `virtio-vga` when the build lacks virglrenderer. Emitting `virtio-vga-gl`
  unconditionally fails with *"'virtio-vga-gl' is not a valid device model
  name"*. The downgrade is reported to the UI, not hidden.
- `-L` must point at `<prefix>/share/qemu`, not `<prefix>/share`, or QEMU
  cannot load `bios-256k.bin`.
- The emulator's QEMU is not standalone: `lib64` and `bin64` are prepended to
  the child's `PATH` (`LaunchSpec::path_dirs`).
- The guest registers with adb as `emulator-5554`, **not** `127.0.0.1:<adbPort>`;
  `adb_serial()` picks the right one per backend.
- A launch is confirmed alive ~1.2 s after spawn, and the QEMU log tail is
  returned on failure. Without that check the UI reported "started" for a
  process that had already died, and the scrcpy step then waited 30 s for adb —
  which looked like a freeze.

`--enable-slirp` is mandatory for the standalone backend: without libslirp,
`-netdev user` is rejected and QEMU aborts with *"network backend 'user' is not
compiled into this binary"*.

The guest boot protocol (super partition, AVB, gfxstream) is **not** complete.
The current launch path is a direct-kernel/virtio prototype; see
[`docs/building.md`](building.md) and [`docs/roadmap.md`](roadmap.md).

## Display: the device gets its own window

The emulator never renders inside the management window. QEMU is started with
`-display none`, and the device surface is shown by **scrcpy** in its own
top-level window, streamed over adb. If scrcpy is unavailable the launcher falls
back to QEMU's SDL window (`-display sdl,gl=es`), so a missing scrcpy degrades
the experience instead of breaking it.

```text
management window (Tauri "main")
        │ start_emulator → QEMU (-display none, hostfwd 5555)
        │ open_display   → scrcpy --serial 127.0.0.1:5555
        ▼
device window (scrcpy, normal resizable window)
        ▲
        │ tracked every 120 ms (client rect, screen coordinates)
key overlay window (Tauri "keyoverlay", frameless, transparent,
                    always-on-top, click-through, never focused)
```

scrcpy is Apache-2.0 and is **not** bundled. It is discovered in this order:
`EASYDROID_SCRCPY` → `scrcpyPath` from config → `<data>/scrcpy/scrcpy.exe` →
`PATH`. The Settings page can download the pinned release
(`scrcpy-win64-v5.0.1.zip`, SHA-256 verified before extraction) into
`<data>/scrcpy`.

## Key mapping

The key-mapping feature has three parts that are deliberately separate:

1. **Editor (webview).** `apps/desktop/src/keymap.ts` renders a canvas shaped
   like the device and produces a `KeyMapConfig`: named schemes, each holding
   bindings. A binding is a percentage-positioned control with a `kind`
   (`tap`, `repeat`, `swipe`, `dpad`, `aim`, `fire`, `cast`, `key`) plus the
   parameters that kind needs. This mirrors MuMu's palette.
2. **Capture (host).** `apps/desktop/src-tauri/src/hotkeys.rs` installs
   `WH_KEYBOARD_LL` and `WH_MOUSE_LL` hooks. A hook callback only checks whether
   the key belongs to the active scheme and pushes work onto a channel; it never
   blocks. Bound keys are swallowed so the emulator window does not see them
   twice; unbound keys pass through untouched.
3. **Injection (host).** A worker thread owns one long-lived
   `adb shell` process (`easydroid-core::input::AdbInput`) and writes
   `input tap` / `input swipe` / `input keyevent` commands to its stdin. A
   per-gesture process spawn would cost ~40 ms, which is too slow for aiming;
   the persistent shell brings it to a single write. Only numbers and validated
   `KEYCODE_*` names are ever written.

The overlay window itself is display-only. It is created with
`WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE`, so the mouse passes
straight through it to the emulator below — all input arrives through the global
hooks, and the overlay cannot swallow a click meant for the game.

Mouse capture is opt-in per scheme: when a scheme has an `aim` binding, the
pointer drives camera movement and the left button fires, so scrcpy is started
with `--mouse=disabled` to avoid double input.

## Renderer path

ANGLE translates OpenGL ES to Direct3D 11. QEMU links against ANGLE's
`libEGL`/`libGLESv2` and exposes GLES to the guest through virtio-gpu. ANGLE is
built separately (`angle/`) and is not vendored. The webview's WebView2 runtime
is unrelated to ANGLE: WebView2 renders the UI, ANGLE renders the guest.

## Plugin capability flow

1. The host validates `plugin.json` (reverse-DNS id, SemVer, API version,
   safe entry path, known permissions).
2. `plugin_session` returns the entry source, optional sibling `style.css`,
   and a random 48-character token bound to that plugin's permissions.
3. Plugin calls go through `plugin_call(token, command, args)`. Rust looks up
   the token, re-checks the permission for that command, and only then touches
   the emulator or analyzer. Tokens are invalidated per plugin when a new
   session is issued.
4. Plugins share the app webview in this version. Permission checks are real;
   JavaScript isolation is not. The trusted-plugin model is documented in
   [`plugins.md`](plugins.md).

## Error reporting flow

The UI sends pasted text or a file path to `analyze_report`. The host builds
device metadata and calls `easydroid-reports` in-process, then writes
`report.json` and `report.md` into `reports/`. Nothing is uploaded. Redaction
is best effort and is disclosed in the report.

## Security boundaries

- Config and data paths are fixed under the data directory; `open_path`
  canonicalizes and refuses paths outside it.
- Plugin assets are resolved with canonicalization, extension allow-listing,
  and a root-prefix check.
- Installations are staged then swapped; symlinks in plugin trees are rejected.
- QEMU is spawned without a shell, with `CREATE_NO_WINDOW` and log redirection.
- The in-app installer downloads proprietary layers only with explicit consent
  and a pinned SHA-256.
- UAC, Windows features, and drivers are never modified automatically.

## Extension points

- Plugins: local folders with declarative permissions (v1 API).
- Patches: `patches/<id>/{patch.json,patch.patch}` validated against a schema.
- Translation installer: official ZIP/HTTPS + SHA-256, allow-listed files.
- QEMU patch series: `qemu/patches/` (GPL-compatible), applied at build time.

SPDX-License-Identifier: GPL-2.0-or-later
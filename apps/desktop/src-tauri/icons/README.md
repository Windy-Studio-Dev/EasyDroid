# App icons

- `easydroid.svg` — vector artwork (source).
- `easydroid.png` — final 1254×1254 raster master supplied for the desktop app.
- `32x32.png`, `128x128.png`, `128x128@2x.png`, `icon.png` — Tauri window and bundle icons.
- `Square512x512Logo.png`, `StoreLogo.png` — 512×512 export variants.
- `icon.ico` — multi-size Windows icon (16–256 px) used by the executable and NSIS bundle.

The PNG/ICO files are generated from the master artwork. Re-export them when the
brand asset changes; Tauri reads the paths listed in `tauri.conf.json`.

The first-party EasyDroid logo and icon artwork in this directory is licensed
under CC BY-SA 4.0, not by the GPL code license. See
[`BRAND-ASSETS.md`](../../../BRAND-ASSETS.md) and
[`LICENSES/CC-BY-SA-4.0.txt`](../../../LICENSES/CC-BY-SA-4.0.txt). The
EasyDroid name and logo are also covered by
[`TRADEMARK.md`](../../../TRADEMARK.md) for trademark-like uses.

SPDX-License-Identifier: GPL-3.0-or-later for this document; the artwork is CC BY-SA 4.0.

# Licensing

EasyDroid uses several licenses because it combines original code with
third-party systems. This page is a practical map, not legal advice.

## This repository

- **Original source** (Tauri app, TypeScript UI, Rust crates, native installer,
  schemas, docs): **GPL-3.0-or-later**, see [`LICENSE`](../LICENSE) and
  [`LICENSES/GPL-3.0-or-later.txt`](../LICENSES/GPL-3.0-or-later.txt).
- **QEMU patch series** under `qemu/patches/`: **GPL-2.0-or-later** (enforced
  by QEMU's license). Patches derived from QEMU code belong here, not in the
  GPL-3.0-or-later tree.
- **First-party logo and icon artwork** listed in
  [`BRAND-ASSETS.md`](../BRAND-ASSETS.md): **CC BY-SA 4.0**, see
  [`LICENSES/CC-BY-SA-4.0.txt`](../LICENSES/CC-BY-SA-4.0.txt). CC BY-SA 4.0 is
  compatible with GPLv3 for combined distributions; the artwork keeps its
  attribution and ShareAlike terms. Third-party logos and marks are excluded.
- **Name and logo as trademarks**: copyright licenses (GPL-3.0-or-later,
  CC BY-SA 4.0) do not grant trademark rights. See
  [`TRADEMARK.md`](../TRADEMARK.md).
- **Earlier releases**: versions previously published under MIT remain
  available under their original MIT terms; releases from this change onward
  are GPL-3.0-or-later.

## Third-party components

| Component | License | Distributed by this repo? |
| --- | --- | --- |
| QEMU | GPL-2.0-or-later | No; built separately (`qemu/`) |
| crosvm | BSD-3-Clause | planned; built separately |
| ANGLE | BSD-3-Clause-like + notices | No; built separately (`angle/`) |
| AOSP 12 | Apache-2.0 (mostly) | No; images built separately (`system/`) |
| Tauri | MIT OR Apache-2.0 | via Cargo/npm |
| Rust crates / npm packages | per their licenses (`Cargo.lock`, `pnpm-lock.yaml`) | dependencies |
| Digitalis (Berberis) | Apache-2.0 | **never** – fetched from upstream releases at build time |
| libhoudini (Intel) | proprietary | **never** – installer downloads at user request |
| libndk (Google) | proprietary | **never** – installer downloads at user request |

## QEMU and the GPL

QEMU is the emulator backend and is GPL-2.0-or-later. EasyDroid's QEMU patches
are published under GPL-2.0-or-later, as derivative works require. If you
distribute a built `qemu-system-x86_64.exe`, you must:

- provide the corresponding source (including the exact patch series and build
  configuration) to recipients, and
- keep the GPL notices and offer equivalent source access for binaries you
  redistribute.

EasyDroid's own code is GPL-3.0-or-later. GPLv3 is compatible with
GPL-2.0-or-later code: each component keeps its own license and EasyDroid's
own work is distributed under GPLv3. When QEMU is invoked as an independent
process the components remain separate works, but a combined distribution must
still satisfy both licenses and QEMU's corresponding-source obligation above.

## crosvm

crosvm is BSD-3-Clause licensed. It is the planned long-term replacement for
QEMU (Windows backend via WHPX). BSD-3-Clause is compatible with GPLv3, so
EasyDroid's GPL-3.0-or-later host code can use crosvm; crosvm itself stays
under its own BSD-3-Clause license.

## ANGLE

ANGLE's BSD-style license permits redistribution with its copyright and
third-party notices. When bundling `libEGL.dll`/`libGLESv2.dll`, include those
notices. The ANGLE source itself is not vendored here.

## LineageOS images

LineageOS/AOSP carry Apache-2.0 and other per-project licenses, plus device
blobs that are not redistributable. EasyDroid does not publish images; builds
happen in a separate workspace and remain the builder's responsibility.

## Proprietary translation layers

libhoudini and libndk/libndk_translation are proprietary. This repository does
not contain, link, or redistribute them. The installer downloads an official
archive only after explicit user consent and verifies a maintainer-pinned
SHA-256. The provider's license applies; do not commit extracted files, do not
include them in releases, and do not claim the project license over them.

## Digitalis (open-source translation layer)

DigitalisX64's `Berberis` ARM64→x86_64 translator is Apache-2.0. Flounder, the
AOSP 17 Cuttlefish device tree, integrates it from source or from its prebuilt
release bundle; those binaries keep their Apache-2.0 notices (`LICENSE`,
`NOTICE`, `SOURCES.json`). EasyDroid's image patcher can inject a bundle into
an image at the user's request, but the bundle is never committed to this
repository and remains under Apache-2.0.

## Google apps

Google Play services, Play Store, and Google apps are **not** included and are
not downloaded by the installer. Users who add them must comply with Google's
terms independently.

## Contributions

By contributing you agree to license original code under GPL-3.0-or-later
(and GPL-2.0-or-later for QEMU patches), and original logo/icon artwork under
CC BY-SA 4.0. Do not submit code you cannot license, decompiled proprietary
code, or binaries. CI rejects obvious binary additions; reviewers check
provenance.

## Trademark summary

The EasyDroid name and logo are project marks. You may describe compatibility
and reuse the artwork under CC BY-SA 4.0 with attribution and ShareAlike;
modified distributions must clearly indicate that they are unofficial and may
not present themselves as the official EasyDroid build. See
[`TRADEMARK.md`](../TRADEMARK.md) and [`BRAND-ASSETS.md`](../BRAND-ASSETS.md).

SPDX-License-Identifier: GPL-3.0-or-later
## Download manifest (component integrity)

Optional components (the AOSP image set, Digitalis, libhoudini, libndk) are described
by `components.json`, generated by
[`scripts/make-manifest.ps1`](../scripts/make-manifest.ps1) and the
`Component manifest` workflow. The manifest carries each archive's HTTPS URL and
its SHA-256, computed from the real files at publish time.

The app refuses to install a component that is absent from the manifest, whose
hash does not match, or whose URL is not HTTPS. There is no hardcoded URL or
hash in the source, so a released binary can never point at an unverified file:
if the manifest is missing the UI says so instead of downloading.

`EASYDROID_MANIFEST` can point at a different manifest for self-hosting or
testing. Whoever publishes a manifest becomes the trust anchor for those files.

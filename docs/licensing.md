# Licensing

EasyDroid uses several licenses because it combines original code with
third-party systems. This page is a practical map, not legal advice.

## This repository

- **Original source** (Tauri app, TypeScript UI, Rust crates, Python analyzer,
  installer scripts, schemas, docs): **MIT**, see [`LICENSE`](../LICENSE).
- **Compatibility patches** under `patches/`: MIT (enforced by the patch
  schema). Patches derived from GPL code belong in the appropriate GPL area,
  not here.
- **Name and logo**: not licensed as trademarks; forks must rebrand. See
  [`TRADEMARK.md`](../TRADEMARK.md). MIT covers code, not branding.

## Third-party components

| Component | License | Distributed by this repo? |
| --- | --- | --- |
| QEMU | GPL-2.0-or-later | No; built separately (`qemu/`) |
| ANGLE | BSD-3-Clause-like + notices | No; built separately (`angle/`) |
| LineageOS/AOSP | Apache-2.0 (mostly) | No; images built separately (`system/`) |
| Tauri | MIT OR Apache-2.0 | via Cargo/npm |
| Rust crates / npm packages | per their licenses (`Cargo.lock`, `pnpm-lock.yaml`) | dependencies |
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

The MIT-licensed app can launch a GPL binary; it does not relicense QEMU. CI
artifacts that contain QEMU must carry source/offer information.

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
include them in releases, and do not claim MIT over them.

## Google apps

Google Play services, Play Store, and Google apps are **not** included and are
not downloaded by the installer. Users who add them must comply with Google's
terms independently.

## Contributions

By contributing you agree to license original code under MIT (and GPL-compatible
terms for QEMU patches). Do not submit code you cannot license, decompiled
proprietary code, or binaries. CI rejects obvious binary additions; reviewers
check provenance.

## Trademark summary

The EasyDroid name/logo are reserved for the official project. You may describe
compatibility and use the name in unmodified official builds, but a modified
distribution must be renamed. See [`TRADEMARK.md`](../TRADEMARK.md).

SPDX-License-Identifier: MIT
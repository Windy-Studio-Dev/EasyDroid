# QEMU patch series

Patches in this directory configure QEMU for EasyDroid's Windows/WHPX + ANGLE
target. They are applied to the pinned QEMU source before configuration.

- License: **GPL-2.0-or-later**, matching QEMU.
- Naming: `NNNN-short-description.patch`, applied in lexical order.
- Scope: only what the launcher needs (WHPX quirks, SDL/EGL/GLES wiring,
  virtio-gpu/Android boot helpers). Keep each patch independently reviewable.
- Upstream first: note the upstream submission status in the patch header or a
  companion `.md`; carry a patch only while necessary.
- No proprietary code, no downloaded binaries, no decompiled material.

## Applying

```bash
cd qemu-<version>
git init && git add . && git commit -m "vendor"
for patch in ../patches/*.patch; do git apply --check "$patch" && git apply "$patch"; done
```

The orchestrator (`crates/easydroid-qemu-build`) performs the same steps and
stops on the first failure.

## Adding a patch

1. Base it on the exact QEMU version pinned by the build script.
2. Include the upstream commit (if any) and a clear commit message header.
3. Rebuild and boot-test: WHPX starts, SDL/GLES display initializes, guest
   console/ADB works.
4. Record the testing environment and the QEMU version in the PR.

This directory is intentionally empty until the first working series lands;
fake patches are worse than none.

SPDX-License-Identifier: GPL-2.0-or-later
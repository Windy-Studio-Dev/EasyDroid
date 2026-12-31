# Translation layer (ARM application support)

x86_64 Android cannot execute ARM-only applications without a translation
layer. EasyDroid knows three, none of which is distributed by this repository:

| Layer | Provider | Notes |
| --- | --- | --- |
| `digitalis` | [DigitalisX64](https://github.com/DigitalisX64) (Apache-2.0) | Open-source ARM64→x86_64 translator on AOSP `Berberis` (`libberberis_arm64.so`). Used by the next-generation Flounder device tree (AOSP 17 / Cuttlefish), with patches ported from [Teto](https://github.com/denialwm/teto). |
| `libhoudini` | Intel | From Intel's Android emulator packages; historically the most compatible on x86 |
| `libndk` / `libndk_translation` | Google | From official Android SDK system images; modern NDK translation |

The legacy `libndk` / `houdini` path remains supported for the current AOSP 12
(WindyDroid) images. The new work targets Digitalis; see the
[Flounder repository](https://github.com/Windy-Studio-Dev/Flounder) and its
`docs/DIGITALIS.md`.

## Why it is separate

The proprietary binaries cannot be relicensed under this project's license and
this project has no redistribution rights. Committing extracted `.so` files,
archives, or images would violate both the provider licenses and this
repository's stated policy. EasyDroid's own license covers the integration
code, patch metadata, and tooling only — never the translator binaries. Even
for the Apache-2.0 Digitalis bundle, the prebuilt binaries are fetched from
their upstream release at build time rather than committed here.

## Digitalis layout

The Digitalis prebuilt bundle (`digitalis-prebuilts-*.tar.gz`, or the Teto
`teto-*.tar` with the same `system/` tree) installs these files under `/system`:

```text
lib64/libberberis_arm64.so                 # native-bridge translator (x86-64 host)
lib64/libberberis_exec_region.so
lib64/libberberis_proxy_*.so               # NDK proxy libraries
lib64/arm64/*.so                           # arm64 guest libraries
bin/arm64/{app_process64,linker64}
bin/berberis_program_runner_arm64
bin/berberis_program_runner_binfmt_misc_arm64
etc/ld.config.arm64.txt
etc/init/berberis.rc
etc/binfmt_misc/arm64_{dyn,exe}
```

and sets:

```properties
ro.dalvik.vm.native.bridge=libberberis_arm64.so
ro.dalvik.vm.isa.arm64=x86_64
ro.enable.native.bridge.exec=1
ro.berberis.flags=disable-ir-check
```

`easydroid-image-patcher --layer digitalis` injects exactly this allow-listed
set into an ext4 system partition inside a `super` image (and patches
`build.prop`):

```powershell
easydroid-image-patcher `
  --system-img system.img `
  --layer digitalis `
  --layer-zip digitalis-prebuilts-android17.tar.gz `
  --layer-sha256 <64 hex> `
  --output system-digitalis.img
```

Use `--layer-zip` for either a local Digitalis `.tar.gz` (or `.tar` from Teto)
or a `.zip`; `--layer-url` + `--layer-sha256` downloads and verifies an HTTPS
source. The archive wrapper directory (`digitalis-prebuilts/` or
`teto-<commit>-.../`) is stripped automatically. `ro.berberis.flags` is written
alongside the other bridge properties.

## Installation flow

1. In **Settings → Translation layer**, select `libhoudini` or `libndk` and save.
2. In **ARM translation layer**, choose an official ZIP or enter an HTTPS URL,
   plus the archive's 64-character SHA-256; accept the provider license.
3. The Rust host downloads if needed, verifies the SHA-256, extracts **only
   allow-listed file names** (no whole-archive extraction), stages the result,
   and swaps it into `<data>/translation/<kind>/`.
4. A `manifest.json` records the archive hash, kind, artifacts, hashes, and
   license metadata. The environment panel shows the directory and file count.

There is no PowerShell downloader and no unverified fallback. Local ZIPs are
still hash-verified; the URL path requires HTTPS.

## Guest-side integration

The translator must be registered inside the guest:

- placing the translator libraries in the image's native library paths;
- setting native-bridge properties (`ro.dalvik.vm.native.bridge`, ISA props);
- installing the layer's init/rc files and, for Houdini, its support files;
- ensuring SELinux labels and the linker namespace can reach them.

This is image work, not something the app installer can do to a running
guest. Two paths exist:

- **In the AOSP tree** — Flounder inherits Digitalis's
  `enable_arm64_to_x86_64.mk` / prebuilt bundle so every image is built with
  the translator already in place.
- **Post-build image patching** — `crates/easydroid-image-patcher` (see
  `--layer digitalis` above) injects the allow-listed files into a copy of an
  existing x86_64 system image, patches `build.prop`, and can disable AVB in
  `vbmeta` so the modified image boots.

The in-app installer stores the payload and the app records the selection.

## Patches

`patches/` contains GPL-3.0-or-later compatibility patches for apps that still misbehave
under a translation layer (properties, shims, wrappers). Patches target the
layer version and are validated by schema and hash. They do not include any
translator code.

## Testing ARM apps

1. Boot an image with the layer injected and `ro.dalvik.vm.native.bridge` set.
2. Install an ARM-only test APK (`adb install`).
3. Verify `getprop ro.dalvik.vm.native.bridge`, `logcat` for the loader, and
   the app launch.
4. On failure, use **Reports → Analyze** with a logcat capture and open an
   issue with the redacted report and layer version.

For Digitalis, `getprop ro.dalvik.vm.native.bridge` should print
`libberberis_arm64.so` and `getprop ro.berberis.flags` should print
`disable-ir-check` on Flounder.

Known limits: 32-bit ARM support varies (Digitalis is arm64-only), some apps
check for emulator/native bridge, Google Play services are not included, and
anti-tamper/anti-emulator apps may refuse to run. Those are application-level
issues, not installer bugs.

## Legal

Review the provider license shown by the app. Do not redistribute the
downloaded binaries, do not commit them, and do not include them in CI
artifacts. Digitalis's prebuilt bundle is Apache-2.0; keep its `LICENSE` and
`NOTICE` when redistributing a Flounder image. The final image you build
remains your responsibility.

SPDX-License-Identifier: GPL-3.0-or-later

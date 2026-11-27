# Translation layer (ARM application support)

x86_64 Android cannot execute ARM-only applications without a translation
layer. EasyDroid supports two, both proprietary and **never distributed by this
repository**:

| Layer | Provider | Notes |
| --- | --- | --- |
| `libhoudini` | Intel | From Intel's Android emulator packages; historically the most compatible on x86 |
| `libndk` / `libndk_translation` | Google | From official Android SDK system images; modern NDK translation |

## Why it is separate

The binaries cannot be relicensed under MIT and this project has no
redistribution rights. Committing extracted `.so` files, archives, or images
would violate both the provider licenses and this repository's stated policy.
The MIT license here covers the integration code, patch metadata, and tooling
only.

## Installation flow

1. The user selects the optional translation component in the installer and
   reads the legal notice.
2. The installer runs `download-translation-layer.ps1` with `-AcceptLicense`.
3. The script loads a maintainer-populated, verified
   `translation-sources.json` (official HTTPS URL, pinned SHA-256, license
   metadata), downloads, verifies, extracts **only known file names** (no
   whole-archive extraction), and stages the result.
4. Files land in `<install>\translation\<kind>\` (or
   `<data>\translation\<kind>\` for portable builds) with a `manifest.json`
   recording source, provider, SHA-256, license, and per-file hashes.
5. In **Settings → Translation layer**, select `libhoudini` or `libndk`; the
   environment panel lists the directory and file count.

If no verified source is configured, setup explains this and skips the
download. It never falls back to an unverified URL. A local official archive
can be supplied with `-LocalZip`; its hash is still checked.

## Guest-side integration (roadmap)

The translator must be registered inside the guest, typically by:

- placing the translator libraries in the image's native library paths;
- setting native-bridge properties (`ro.dalvik.vm.native.bridge`, ISA props);
- installing the layer's init/rc files and, for Houdini, its support files;
- ensuring SELinux labels and the linker namespace can reach them.

This is image work, not something a Windows installer can do to a running
guest. The intended pipeline applies these changes to a **copy** of the
LineageOS image in the build/workspace (see
[`patches/README.md`](../patches/README.md) and `system/`). The current
installer stores the payload and the app records the selection; automated
injection is on the roadmap.

## Patches

`patches/` contains MIT compatibility patches for apps that still misbehave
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

Known limits: 32-bit ARM support varies, some apps check for emulator/native
bridge, Google Play services are not included, and anti-tamper/anti-emulator
apps may refuse to run. Those are application-level issues, not installer bugs.

## Legal

Review the provider license shown by the installer. Do not redistribute the
downloaded binaries, do not commit them, and do not include them in CI
artifacts. The final image you build remains your responsibility.

SPDX-License-Identifier: MIT
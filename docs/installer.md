# Installer

Two packaging paths exist:

- **Primary**: Tauri's NSIS target
  (`pnpm --dir apps/desktop tauri build`) – per-user install, WebView2
  bootstrapper, uninstaller. Used by the release workflow.
- **Alternate**: Inno Setup 6 script
  [`installer/windows/easydroid.iss`](../installer/windows/easydroid.iss) –
  produces a full-featured setup with the opt-in translation-layer component.

Both are documented in [`installer/README.md`](../installer/README.md). Neither
bundles proprietary translation binaries.

## What setup does

- Installs the app under `%LOCALAPPDATA%\Programs\EasyDroid` (per user; admin
  is optional, never required).
- Warns if the Windows Hypervisor Platform DLL or WebView2 is missing; it does
  **not** enable Windows features or install drivers silently.
- Offers the optional ARM translation component. If selected, setup shows the
  provider-license/legal notice, then runs a PowerShell downloader with
  `-AcceptLicense`.
- Downloads only from a verified catalog entry (HTTPS + pinned SHA-256),
  extracts only known translation files, stages and swaps them, and writes a
  manifest. Missing/invalid sources are reported and skipped without breaking
  the app install.
- Leaves user data (images, logs, reports, plugins) in the data directory on
  uninstall; the app itself and downloaded translation trees are removed.

## Translation source catalog

Maintainers provide `installer/windows/translation-sources.json` (never
committed in this repository; the example is a template) with official URLs,
hashes, sizes, and license metadata. The installer copies it next to the
downloader. Without it, the optional component is skipped with an explanation –
the build never falls back to an unverified URL.

## Building the alternate installer

```powershell
pnpm --dir apps/desktop tauri build
# payload is under apps/desktop/src-tauri/target/release (or bundle/nsis)
# copy EasyDroid.exe + resources to artifacts/windows, then:
iscc /DMyAppVersion=0.1.0 /DPayloadDir="..\..\artifacts\windows" easydroid.iss
```

See the installer README for the exact payload layout and CI notes
(`choco install innosetup`).

## Signing and updates

Code signing is not configured in this repository. For a public release, sign
the executable/installer with your own certificate and publish hashes. Do not
commit `.pfx`, passwords, or certificates; use repository secrets in CI. Auto-
update is not implemented yet; releases are manual downloads.

## Legal notice

libhoudini/libndk are proprietary. Setup shows the provider license and
requires explicit consent; the files are downloaded from official sources and
verified locally. EasyDroid's MIT license does not cover them. Do not build
artifacts that include downloaded translation binaries.

SPDX-License-Identifier: MIT
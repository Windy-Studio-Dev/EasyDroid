# Windows installer and translation-layer setup

EasyDroid's primary release artifact is the Tauri NSIS installer. This
directory contains an **Inno Setup 6** packaging path used for advanced and
manual builds, plus the opt-in downloader that sets up ARM application support.

## Why translation layers are downloaded, not bundled

`libhoudini` (Intel) and `libndk` / `libndk_translation` (Google) are
proprietary binaries. They are **not** part of EasyDroid and are **never**
committed to this repository. The user chooses the optional component during
setup, sees the legal notice, and the downloader fetches an archive from an
official source, verifies a pinned SHA-256, and writes a manifest.

- `libhoudini` comes from Intel's Android emulator packages.
- `libndk` comes from Google's official Android SDK system images.
- The provider's license applies to the extracted files. Redistribution is not
  granted by EasyDroid's MIT license.

## Building the Inno Setup package

Prerequisites: Inno Setup 6 (`iscc` on `PATH`), a built Tauri payload in
`artifacts/windows` (see `pnpm --dir apps/desktop tauri build`), and an icon at
`apps/desktop/src-tauri/icons/icon.ico`.

```powershell
cd installer\windows
iscc /DMyAppVersion=0.1.0 /DPayloadDir="..\..\artifacts\windows" easydroid.iss
```

The result lands in `installer/windows/Output/`. The script installs per user
under `%LOCALAPPDATA%\Programs\EasyDroid`, requires 64-bit Windows 10+, warns
when WHPX or WebView2 is missing, and offers an optional desktop shortcut.

To ship the opt-in translation flow, place a **verified**
`translation-sources.json` next to the script before compiling. Without it, the
installer explains that no source is configured and skips the download; it
never falls back to an unverified URL. Only `translation-sources.example.json`
belongs in git.

## Filling in a verified source

Copy `translation-sources.example.json` to `translation-sources.json` and fill
each field for one official archive:

| Field | Requirement |
| --- | --- |
| `source_url` | Absolute HTTPS URL of the official archive |
| `sha256` | SHA-256 of the exact archive bytes, 64 hex characters |
| `size_bytes` | Optional archive size in bytes |
| `license_name`, `license_url` | Provider license shown to the user |
| `kind` | `houdini` or `ndk` |
| `android_api`, `abi` | Target Android API level and architecture |

Verify the hash from the official source and record where it came from. Never
invent URLs or checksums, and never extract binaries into the repository for
testing installs (use a temporary folder).

## Running the downloader manually

```powershell
powershell.exe -NoProfile -ExecutionPolicy Bypass `
  -File .\download-translation-layer.ps1 `
  -AppDir "$env:LOCALAPPDATA\Programs\EasyDroid" `
  -SourcesFile .\translation-sources.json `
  -SourceId ndk-x86_64-api30 `
  -AcceptLicense
```

Use `-LocalZip <path>` to install from an already-downloaded official archive;
the SHA-256 is still verified, and no network request is made. Set `-LogPath`
to control the transcript location. Exit code `0` means success; the installer
treats non-zero as a non-fatal optional-component failure and leaves the app
usable.

The script refuses: missing `-AcceptLicense`, non-HTTPS URLs, empty or
malformed SHA-256 values, mismatched hashes, oversized/invalid archives,
unexpected archive entries, and duplicate kind selections. It stages files and
swaps them into place, keeps a `manifest.json` next to the binaries, is
idempotent for the same pinned hash, and removes temporary files.

## Developer fetch helper

`scripts/fetch-translation-layer.ps1` wraps the downloader to materialize a
verified payload into a development directory instead of an installed app. It
also requires `-AcceptLicense`.

## Troubleshooting

- **“No eligible translation source is configured”** – the sources file has
  empty URLs/hashes. Fill them in; this is intentional.
- **SHA-256 mismatch** – the upstream archive changed or the pin is wrong.
  Re-download from the official page, re-verify, and update the pin in a PR
  that records the source and review.
- **WHPX warning** – enable *Windows Hypervisor Platform* in *Turn Windows
  features on or off* and enable virtualization in firmware. Setup does not
  change Windows features.
- **WebView2 warning** – install the Evergreen WebView2 Runtime and rerun
  setup.
- **Download failure but app works** – the translation component is optional;
  ARM apps will fail until it is installed. The transcript path is printed in
  the log and by the installer.

## CI notes

`iscc` is available on GitHub-hosted Windows runners after
`choco install innosetup --no-progress -y`. Release workflows may choose
Tauri's NSIS target; this Inno path is kept for reproducible manual packaging.
No proprietary payload is uploaded as an artifact by this repository.

SPDX-License-Identifier: MIT
# Packaging and distribution

EasyDroid is packaged with **Tauri**. There is no separate setup scripting
system: application packaging and optional components are handled by Tauri and
the Rust host.

## Desktop installer

```powershell
pnpm --dir apps/desktop install
pnpm --dir apps/desktop tauri build
```

The NSIS bundle is written under
`apps/desktop/src-tauri/target/release/bundle/nsis/`. It installs per user,
bootstraps WebView2, and never bundles proprietary translation binaries.

## Translation layer (in-app)

libhoudini / libndk are proprietary. They are installed from the app:

1. **Settings → Translation layer** select `libhoudini` or `libndk` and save.
2. In **ARM translation layer**, choose an official ZIP or enter an HTTPS URL,
   plus the archive's 64-character SHA-256.
3. Accept the provider license and press **Install translation layer**.
4. Rust downloads (if needed), verifies the hash, extracts only allow-listed
   file names, stages the result, swaps it into
   `<data>/translation/<kind>/`, and writes a `manifest.json`.

The URL path requires HTTPS; local ZIPs are still hash-verified. No unverified
fallback exists. See [`translation-layer.md`](translation-layer.md) for legal
and guest-integration details.

## Signing and updates

Code signing is not configured in this repository. Public releases should sign
the executable/installer with the maintainer's certificate, publish hashes, and
keep signing material in CI secrets (never in git). Auto-update is not
implemented yet.

## CI

`.github/workflows/release.yml` builds the NSIS artifact on a version tag via
`tauri-action`, uploads the installer, and adds a licensing notice. No
proprietary payload is uploaded by this repository.

SPDX-License-Identifier: GPL-2.0-or-later
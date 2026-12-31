# Patches and the image pipeline

EasyDroid separates three things that are often mixed together:

1. **Host application** – GPL-3.0-or-later code in this repository (Tauri, plugin host,
   analyzer, in-app installer).
2. **Guest image** – LineageOS build artifacts, never committed, with their own
   Apache-2.0-heavy licensing.
3. **Translation layer** – open-source Digitalis (Berberis, Apache-2.0) for the
   AOSP 17 Flounder tree, or the legacy proprietary libhoudini/libndk binaries,
   downloaded by the user's in-app installer choice, never committed or
   redistributed.

`patches/` holds GPL-3.0-or-later compatibility material for the guest or for the
translation setup: property changes, wrapper scripts, SELinux snippets, or
small shims. Proprietary code and extracted binaries do not belong here. For
Digitalis, the upstream `enable_arm64_to_x86_64.mk` and `berberis.rc` install
the translator; patches only carry compatibility fixes above that baseline.

## Patch contract

Each patch is a directory:

```text
patches/<id>/
  patch.json      # metadata, validated by schemas/patch.schema.json
  patch.patch     # unified diff, referenced and hashed by patch.json
  README.md       # optional reproduction notes
```

Required metadata: `schemaVersion: 1`, `id`, `title`, `summary`,
`target.applications`, `patch.file`, `patch.format: "unified-diff"`,
`patch.sha256`, and `license: "GPL-3.0-or-later"`. Optional: API/ABI/layer/image bounds,
`fixes`, `author`, upstream provenance, notes. See
[`patches/README.md`](../patches/README.md) and the example
[`native-bridge-props-houdini`](../patches/examples/native-bridge-props-houdini).
`target.translationLayers` accepts `houdini`, `libndk`, `digitalis` and `none`.

## Intended application flow

```text
choose image + translation layer + app reports
        │
        ├─ select patches whose target bounds match
        ├─ verify patch.sha256 and metadata schema
        ├─ copy the image workspace (never edit the pristine image)
        ├─ apply diffs (git apply --check, then apply)
        ├─ inject/configure the translation layer (outside this repo)
        └─ boot smoke test; record result
        ▼
patched workspace / issue attachments
```

Tooling for selection and application is still being built; the format is
stable so patches can be contributed and reviewed now. No patch is applied
automatically by the desktop app.

## Contributing a patch

1. Reproduce on a current image; capture a redacted report and the exact app
   version, layer version, and image build.
2. Keep the diff minimal and explain why a host-side fix is not possible.
3. Verify the diff applies cleanly to the stated base path.
4. Compute the hash (`Get-FileHash patch.patch -Algorithm SHA256`, lowercase)
   and update `patch.json`.
5. Run `cargo test -p easydroid-reports --test contracts` (CI does too).
6. Confirm you can license the contribution under GPL-3.0-or-later and did not paste
   decompiled proprietary code.

## Review checklist

- Does the patch actually fix the reported failure, on the stated layer?
- Is it scoped to the packages it claims (no global side effects)?
- Are the target bounds accurate (API level, ABI, layer, image)?
- Is the hash correct and the license GPL-3.0-or-later?
- Any security impact (SELinux, linker paths, init scripts)?

SPDX-License-Identifier: GPL-3.0-or-later

# Compatibility patches

`patches/` holds GPL-3.0-or-later, source-level compatibility patches for
applications that misbehave under EasyDroid's translation layer or graphics
stack. Examples: a `build.prop` property, a wrapper script, a shim library
source file, or an SELinux policy snippet.

**No proprietary binaries live here.** libhoudini, libndk, Google apps, and
LineageOS images are never committed. A patch may *target* them, but it must be
plain text and licensed GPL-3.0-or-later.

## Layout

```text
patches/
  <patch-id>/
    patch.json      # metadata (schema below)
    patch.patch     # unified diff; path referenced by patch.json
  examples/         # validated examples, not auto-applied
  schema/           # README link to ../../schemas/patch.schema.json
```

`patch.json` fields (see
[`schemas/patch.schema.json`](../schemas/patch.schema.json)):

- `id`, `title`, `summary` – stable identifier and human description;
- `target.applications` – affected Android package names;
- `target.androidApi`, `target.abis`, `target.translationLayers`,
  `target.systemImages` – optional compatibility bounds;
- `patch.file`, `patch.format` (`unified-diff`), `patch.basePath`,
  `patch.sha256` – the diff and its pinned hash;
- `fixes` – observed failure signatures this addresses;
- `license` – must be `GPL-3.0-or-later`; patches that cannot be GPL-3.0-or-later belong outside this
  directory (for example QEMU GPL patches under [`qemu/patches`](../qemu/patches));
- `upstream`, `author`, `createdAt`, `notes` – provenance.

## Applying patches

Patch application tooling is part of the image pipeline and is still being
built; the metadata and diff format are stable now so contributions can land
early. Intended flow: select patches for the target image and installed
translation layer, verify each diff hash, apply into a **copy** of the image
workspace, then boot the result for a smoke test. Patches are never executed
on the host and never modify the pristine image.

When contributing:

1. Reproduce the failure on a current EasyDroid image; include the redacted
   report (Reports → Analyze) and the app version.
2. Keep the diff minimal and idempotent where possible; state the
   translation-layer version it was verified with.
3. Compute the hash with
   `Get-FileHash patch.patch -Algorithm SHA256` (PowerShell) and put the
   lowercase value in `patch.json`.
4. Validate metadata against the schema (CI does this automatically).
5. Confirm you have the right to license the patch under GPL-3.0-or-later; do not paste
   decompiled proprietary code.

SPDX-License-Identifier: GPL-3.0-or-later

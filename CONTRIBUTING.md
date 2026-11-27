# Contributing to EasyDroid

Thanks for helping. EasyDroid is an open-source Android emulator for Windows
x86_64 (QEMU + WHPX, ANGLE, LineageOS, Tauri).

## Ground rules

- Be respectful; assume good intent. Harassment is not tolerated.
- **Never commit proprietary binaries** or extracted files from libhoudini,
  libndk, Google apps, or LineageOS images. CI rejects obvious cases, but you
  are responsible for what you push.
- Source you author is contributed under the MIT license. Patches that
  necessarily derive from GPL components (QEMU) are published under
  GPL-2.0-or-later; state this in the patch metadata.
- Do not use the EasyDroid name/logo for forks; see [TRADEMARK.md](TRADEMARK.md).

## Development setup

Prerequisites: Windows 10/11 x64, Visual Studio Build Tools (Desktop C++
workload and Windows SDK), Rust 1.82+, Node.js 20+ with pnpm, Python 3.9+,
WebView2. For emulator work: WHPX enabled, MSYS2 (for QEMU), and the
LineageOS sources.

```powershell
pnpm --dir apps/desktop install
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
python -m unittest discover -s python/tests -v
pnpm --dir apps/desktop build
```

Run the app with `pnpm --dir apps/desktop tauri dev`. QEMU/ANGLE/LineageOS
artifacts are optional for UI work; the environment panel shows what is
missing.

## Pull requests

1. Keep the change focused; describe the user-visible effect.
2. Add tests for new logic (Rust unit tests, Python `unittest`, schema
   fixtures).
3. Run the checks above, or let CI do it.
4. Update docs when you change a contract: plugin manifest, patch metadata,
   report JSON, installer sources, QEMU arguments.
5. Patch submissions go in `patches/<id>/` with `patch.json` + `.patch` and a
   short README; include the upstream source URL and license.

## Commit messages

Conventional-ish prefixes help: `feat:`, `fix:`, `docs:`, `build:`, `ci:`,
`refactor:`, `test:`, `chore:`. Example:
`feat(plugins): reject manifest entries escaping the plugin directory`.

## Reporting bugs

Use the issue templates. For emulator bugs include: Windows build, CPU,
whether virtualization/WHPX is enabled, QEMU/ANGLE versions, system image
build, translation layer (and version), the redacted report from
**Reports → Analyze**, and the QEMU log tail.

For security issues, follow [SECURITY.md](SECURITY.md) instead.
# Pull request

## What changes

<!-- A short description, including user-visible effects. -->

## Why

<!-- The problem this fixes or the milestone it advances. -->

## Checks

- [ ] `cargo fmt --all -- --check`
- [ ] `cargo clippy --workspace --all-targets -- -D warnings` (CI if the local MSVC toolchain is missing)
- [ ] `cargo test --workspace` (includes report/patch/plugin contracts)
- [ ] `pnpm --dir apps/desktop build`
- [ ] No proprietary binaries, extracted images, or credentials are included.
- [ ] New contracts (plugin manifest, patch metadata, report JSON, QEMU args) are documented and schema-checked.
- [ ] I can license the contribution under GPL-3.0-or-later (GPL-2.0-or-later for `qemu/` patches; CC BY-SA 4.0 for logo/icon artwork).

## Notes for reviewers

<!-- Screenshots, test environment, known limitations. -->

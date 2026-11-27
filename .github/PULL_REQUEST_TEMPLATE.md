# Pull request

## What changes

<!-- A short description, including user-visible effects. -->

## Why

<!-- The problem this fixes or the milestone it advances. -->

## Checks

- [ ] `cargo fmt --all -- --check`
- [ ] `cargo clippy --workspace --all-targets -- -D warnings` (CI if the local MSVC toolchain is missing)
- [ ] `cargo test --workspace`
- [ ] `pnpm --dir apps/desktop build`
- [ ] `cd python && python -m unittest discover -s tests -v`
- [ ] `python scripts/validate-contracts.py`
- [ ] No proprietary binaries, extracted images, or credentials are included.
- [ ] New contracts (plugin manifest, patch metadata, report JSON, QEMU args) are documented and schema-checked.
- [ ] I can license the contribution under MIT (GPL-compatible for `qemu/` patches).

## Notes for reviewers

<!-- Screenshots, test environment, known limitations. -->
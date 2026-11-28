# Repository schemas

JSON Schemas (draft 2020-12) that define the contracts between the Rust host,
the Rust analyzer, plugins, and compatibility patches.

| Schema | Used by |
| --- | --- |
| [`plugin.schema.json`](plugin.schema.json) | `plugin.json` in every plugin; validated in Rust and CI |
| [`patch.schema.json`](patch.schema.json) | `patch.json` in `patches/<id>/`; validated in CI |
| [`report.schema.json`](report.schema.json) | JSON output of `easydroid-reports` |

Examples: [`examples/plugins/hello-world`](../examples/plugins/hello-world) and
[`patches/examples`](../patches/examples). CI validates both examples against
these schemas.

Plugins may include unknown top-level fields; the Rust manifest preserves them
so newer plugins do not lose metadata on a round trip. Unknown **permissions**
are rejected: a plugin cannot claim a capability the host does not understand.

SPDX-License-Identifier: GPL-2.0-or-later
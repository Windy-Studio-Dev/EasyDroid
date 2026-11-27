# Repository schemas

JSON Schemas (draft 2020-12) that define the contracts between the Rust host,
the Python analyzer, plugins, and compatibility patches.

| Schema | Used by |
| --- | --- |
| [`plugin.schema.json`](plugin.schema.json) | `plugin.json` in every plugin; validated in Rust and CI |
| [`patch.schema.json`](patch.schema.json) | `patch.json` in `patches/<id>/`; validated in CI |
| [`../python/easydroid_reports/schema/report.schema.json`](../python/easydroid_reports/schema/report.schema.json) | JSON output of `easydroid-reports` |

Examples: [`examples/plugins/hello-world`](../examples/plugins/hello-world) and
[`patches/examples`](../patches/examples). CI validates both examples against
these schemas.

Plugins may include unknown top-level fields; the Rust manifest preserves them
so newer plugins do not lose metadata on a round trip. Unknown **permissions**
are rejected: a plugin cannot claim a capability the host does not understand.

SPDX-License-Identifier: MIT
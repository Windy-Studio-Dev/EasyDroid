# Error reports

The report analyzer is a native Rust crate (`crates/easydroid-reports`). It
turns raw Android crash data into a redacted, classified report that users can
attach to GitHub issues. It never uploads anything and needs no external
runtime.

## Pipeline

```mermaid
flowchart LR
  A["logcat / tombstone / ANR"] --> B["Reports page"]
  B --> C["Tauri analyze_report"]
  C --> D["easydroid-reports"]
  D --> E["parse + classify + redact"]
  E --> F["report.json + report.md"]
  F --> G["preview / copy / open folder"]
```

The UI sends pasted text or a file path to `analyze_report`. The host reads the
input (8 MiB text / 64 MiB file limits), builds device metadata, calls the
crate, writes `reports/report-<stamp>/{report.json,report.md}`, and returns both
to the UI. No network access is involved.

## Report contract

The JSON contract is
[`schemas/report.schema.json`](../schemas/report.schema.json) (2020-12).
Top-level keys: `report_version`, `tool`, `generated_at`, `source`, optional
`device`, `classification`, `crash`, `findings`, `suggestions`, `redactions`,
`notes`.

Inputs: logcat threadtime/brief, ANR traces, native crashes, and tombstones.
The parser extracts package/process, Java exception, signal, abort message,
ANR reason, and up to 60 stack/backtrace lines.

## Classification

Categories: `angle_renderer`, `translation_layer`, `abi_mismatch`,
`system_image`, `qemu_whpx`, `storage`, `permission`, `network`, `memory`,
`graphics_other`, `unknown`. Severities: `blocker`, `high`, `medium`, `low`,
`info`; confidence is 0–1. The rule table is ordered (ABI, translation, ANGLE,
WHPX, image, storage, permission, network, memory, graphics, unknown) and every
result lists the matching evidence as signals. It is a triage aid, not a root
cause claim.

## Redaction

Default on: emails, Windows `C:\Users\<name>` paths, POSIX home paths, Android
serial numbers, IPv4 addresses, JWT-like tokens, and phone numbers. Counts and
kinds are recorded in `redactions`. Redaction is a pattern pass: review the
report before public posting.

## Development

```powershell
cargo test -p easydroid-reports
```

Tests cover fixtures (fatal exception, brief logcat, ANR, native crash,
tombstone), redaction, classification priority, metadata, and contract checks
(patch hash + example plugin + report schema). There is no sidecar or external
runtime dependency in release builds.

SPDX-License-Identifier: GPL-2.0-or-later
# Error reports

The Python analyzer turns raw Android crash data into a redacted, classified
report that users can attach to GitHub issues. It never uploads anything and
never needs network access.

## Pipeline

```text
logcat / tombstone / ANR trace
        │  paste or file picker
        ▼
Tauri command analyze_report
        │  writes reports/capture-<stamp>.log + meta.json
        ▼
python -m easydroid_reports analyze --log … --meta … --json-out … --md-out …
        │
        ├─ parse logcat/threadtime/brief/tombstone
        ├─ classify via ordered rule table (evidence + confidence)
        ├─ redact PII patterns
        └─ render report.json + report.md
        ▼
UI preview, copy Markdown, open folder
```

## CLI contract

```text
easydroid-reports analyze --log PATH [--meta PATH] [--json-out PATH] [--md-out PATH] [--no-redact]
```

Exit codes: `0` success, `2` bad input (missing/unreadable file, invalid meta
JSON), `1` unexpected failure. JSON goes to `--json-out` or stdout. Metadata
may include `app_version`, `qemu_version`, `angle_version`, and
`device {model, api_level, abi, system_image, translation_layer, renderer}`,
plus `notes`.

The JSON contract is
[`report.schema.json`](../python/easydroid_reports/schema/report.schema.json)
(2020-12). Top-level keys: `report_version`, `tool`, `generated_at`, `source`,
optional `device`, `classification`, `crash`, `findings`, `suggestions`,
`redactions`, `notes`.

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
kinds are recorded in `redactions`. `--no-redact` keeps raw values, adds a
`redaction-disabled` finding, and is intended for local analyzer debugging.
Redaction is a pattern pass: **review before public posting**.

## Integration and packaging

The host runs the module if it can find the development package (walks up for
`python/easydroid_reports`), or uses `python`/`python3` from PATH / the Settings
override. `PYTHONPATH` is set for dev runs. Release packaging will ship a
PyInstaller one-folder sidecar while keeping this CLI stable; the sidecar path
will be selected before module launch.

Privacy: reports stay under `<data>/reports`, are never auto-sent, and the
`open_path` command can only open paths inside the app data directory.

## Development

```powershell
cd python
python -m unittest discover -s tests -v
python -m easydroid_reports analyze --log tests/fixtures/logcat_fatal.txt --meta tests/fixtures/meta.json --json-out out.json --md-out out.md
```

`scripts/validate-contracts.py` validates a generated report against the
schema. CI runs the tests with `jsonschema` installed and validates and
redacts the fixtures.

SPDX-License-Identifier: MIT
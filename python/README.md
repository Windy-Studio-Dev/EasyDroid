# easydroid-reports

Python analyzer behind the **Reports** page of EasyDroid. It turns logcat
output, an ANR trace, or an Android tombstone into a redacted JSON + Markdown
report that a user can attach to a GitHub issue.

- Standard library only at runtime; Python 3.9+.
- MIT licensed. No network access, no uploads.
- Classification is heuristic and always lists the evidence it used.
- Redaction is best effort and **must be reviewed before public posting**.

## Usage

```powershell
python -m easydroid_reports analyze `
  --log logcat.txt `
  --meta device.json `
  --json-out report.json `
  --md-out report.md
```

- `--log` (required): logcat text, tombstone, or mixed input.
- `--meta` (optional): JSON with `app_version`, `qemu_version`,
  `angle_version`, `device { model, api_level, abi, system_image,
  translation_layer, renderer }`, and `notes` (string or list).
- `--json-out`: write JSON to a file instead of stdout.
- `--md-out`: also write a Markdown report.
- `--no-redact`: keep raw values; the report records a warning finding.

Exit codes: `0` success, `2` bad input (missing/unreadable file, invalid JSON),
`1` unexpected failure. The Rust host treats stderr as the user-facing error.

Install the console script with `pip install -e python` from the repository
root, then run `easydroid-reports analyze ...`.

## Report contract

The JSON follows [`schema/report.schema.json`](easydroid_reports/schema/report.schema.json)
(JSON Schema 2020-12). Top-level keys: `report_version`, `tool`,
`generated_at`, `source`, optional `device`, `classification`, `crash`,
`findings`, `suggestions`, `redactions`, `notes`.

Classification categories: `angle_renderer`, `translation_layer`,
`abi_mismatch`, `system_image`, `qemu_whpx`, `storage`, `permission`,
`network`, `memory`, `graphics_other`, `unknown`. Severities: `blocker`,
`high`, `medium`, `low`, `info`. Each classification carries `signals` with
the matching evidence.

## Redaction

Emails, Windows/POSIX home paths, Android serial numbers, IPv4 addresses,
JWT-like tokens, and phone numbers are replaced with stable placeholders such
as `[redacted-email]`, `[redacted-ip]`, `[redacted-serial]`. Counts are
reported per kind. Keys and the report structure are never changed. Use
`--no-redact` only for local debugging of the analyzer.

## Development

```powershell
cd python
python -m unittest discover -s tests -v
```

Optional schema validation: `pip install -e ".[test]"`. CI installs
`jsonschema` and validates a generated report against the schema.

## Rust integration

The Tauri host calls this package as a sidecar (`python -m easydroid_reports`),
writes the captured log and metadata to the app's reports directory, then reads
`report.json` and `report.md`. A PyInstaller one-folder build is planned for
release packaging; the module CLI stays the stable interface.
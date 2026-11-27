# Security policy

## Reporting a vulnerability

Do not open a public issue for a vulnerability that could lead to code
execution, sandbox escape, credential theft, or installer tampering. Use
GitHub's private vulnerability reporting on this repository, or contact the
maintainers listed on the repository profile.

Include: affected version/commit, Windows version, reproduction steps, and
whether a plugin or translation layer is involved. We aim to acknowledge within
7 days and to publish an advisory once a fix is available.

## Threat model

The desktop app runs with the user's privileges. The main trust boundaries are:

1. **Plugins.** Plugins are user-installed code running in the Tauri WebView.
   The runtime issues a per-plugin capability token and checks declarative
   permissions in Rust; it does not sandbox the plugin's JavaScript. Only
   install plugins you trust. A sandboxed plugin execution model (isolated
   WebView/worker with a postMessage bridge) is on the roadmap.
2. **Translation layers.** libhoudini/libndk are proprietary binaries
   downloaded at install time from official sources, verified against pinned
   SHA-256 values. The installer never ships them, and the app never downloads
   them silently.
3. **System images and patches.** Patch metadata is validated against a schema;
   patches are applied to a user-supplied image in a workspace copy, never
   executed by the host.
4. **Error reports.** Reports are redacted before display/export and are never
   uploaded automatically.

## Supported versions

Only the latest release and `main` receive security fixes during the scaffold
phase.
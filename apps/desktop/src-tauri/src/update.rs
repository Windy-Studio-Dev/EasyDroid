// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 EasyDroid contributors

//! Update checking against the project's GitHub releases.
//!
//! Deliberately not `tauri-plugin-updater`: that plugin requires signed update
//! manifests and a key pair baked into the build, which is a lot of machinery
//! for a project whose releases are public. This module only *tells* the user a
//! newer version exists and hands them the download URL - it never executes an
//! installer on its own, so a compromised release channel cannot silently run
//! code.
//!
//! The network call happens on a blocking thread with a short timeout: a slow
//! or blocked GitHub must never delay application start.

use serde::{Deserialize, Serialize};

/// Owner/repo the releases are read from.
const RELEASES_URL: &str = "https://api.github.com/repos/Windy-Studio-Dev/WindyDroid/releases/latest";

/// What the UI needs to render an "update available" prompt.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    /// True when the remote tag is newer than `current_version`.
    pub available: bool,
    /// The running version, without a leading `v`.
    pub current_version: String,
    /// The remote tag, without a leading `v`.
    pub latest_version: String,
    /// Release page, opened in the browser when the user accepts.
    pub release_url: String,
    /// Release notes (markdown), already truncated for display.
    pub notes: String,
}

/// Compare two dotted version strings.
///
/// Returns true when `candidate` is strictly newer than `current`. Numeric
/// components compare numerically; a pre-release suffix (`-alpha.1`) makes the
/// version *older* than the same numbers without one, which matches semver and
/// keeps `0.1.0-alpha` from being offered as an upgrade over `0.1.0`.
pub fn is_newer(candidate: &str, current: &str) -> bool {
    fn split(v: &str) -> (Vec<u64>, Option<String>) {
        let v = v.trim().trim_start_matches('v');
        let (nums, pre) = match v.split_once('-') {
            Some((n, p)) => (n, Some(p.to_string())),
            None => (v, None),
        };
        let parts = nums
            .split('.')
            .map(|p| p.parse::<u64>().unwrap_or(0))
            .collect::<Vec<_>>();
        (parts, pre)
    }

    let (a_nums, a_pre) = split(candidate);
    let (b_nums, b_pre) = split(current);
    for i in 0..a_nums.len().max(b_nums.len()) {
        let a = a_nums.get(i).copied().unwrap_or(0);
        let b = b_nums.get(i).copied().unwrap_or(0);
        if a != b {
            return a > b;
        }
    }
    // Same numbers: a release beats a pre-release of that release.
    match (a_pre, b_pre) {
        (None, Some(_)) => true,
        (Some(_), None) => false,
        _ => false,
    }
}

/// Extract the fields we need from the GitHub JSON, tolerating missing keys.
pub fn parse_release(json: &str, current_version: &str) -> Option<UpdateInfo> {
    let value: serde_json::Value = serde_json::from_str(json).ok()?;
    let tag = value.get("tag_name")?.as_str()?.to_string();
    let url = value
        .get("html_url")
        .and_then(|v| v.as_str())
        .unwrap_or("https://github.com/Windy-Studio-Dev/WindyDroid/releases")
        .to_string();
    let mut notes = value
        .get("body")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    // Keep the prompt readable; the release page has the full text.
    if notes.chars().count() > 1200 {
        notes = notes.chars().take(1200).collect::<String>() + "…";
    }

    let latest = tag.trim_start_matches('v').to_string();
    let current = current_version.trim_start_matches('v').to_string();
    Some(UpdateInfo {
        available: is_newer(&latest, &current),
        current_version: current,
        latest_version: latest,
        release_url: url,
        notes,
    })
}

/// Query GitHub for the newest release. `None` on any network/parse failure.
#[cfg(windows)]
pub fn check_for_update(current_version: &str) -> Option<UpdateInfo> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let output = std::process::Command::new("curl.exe")
        .args([
            "-s",
            "-L",
            "--max-time",
            "8",
            "-H",
            "Accept: application/vnd.github+json",
            "-H",
            "User-Agent: EasyDroid",
            RELEASES_URL,
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    parse_release(&String::from_utf8_lossy(&output.stdout), current_version)
}

#[cfg(not(windows))]
pub fn check_for_update(_current_version: &str) -> Option<UpdateInfo> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numeric_ordering() {
        assert!(is_newer("0.2.0", "0.1.0"));
        assert!(is_newer("0.10.0", "0.9.9"));
        assert!(!is_newer("0.1.0", "0.1.0"));
        assert!(!is_newer("0.1.0", "0.2.0"));
    }

    #[test]
    fn prerelease_is_older_than_its_release() {
        assert!(!is_newer("0.1.0-alpha", "0.1.0"));
        assert!(is_newer("0.1.0", "0.1.0-alpha"));
        assert!(is_newer("0.2.0-alpha", "0.1.0"));
    }

    #[test]
    fn leading_v_is_ignored() {
        assert!(is_newer("v0.2.0", "0.1.0"));
        assert!(!is_newer("v0.1.0", "0.1.0"));
    }

    #[test]
    fn parses_a_github_release() {
        let json = r#"{"tag_name":"v0.2.0","html_url":"https://example/rel","body":"notes"}"#;
        let info = parse_release(json, "0.1.0").unwrap();
        assert!(info.available);
        assert_eq!(info.latest_version, "0.2.0");
        assert_eq!(info.current_version, "0.1.0");
    }

    #[test]
    fn missing_fields_do_not_panic() {
        assert!(parse_release("{}", "0.1.0").is_none());
        assert!(parse_release("not json", "0.1.0").is_none());
    }
}

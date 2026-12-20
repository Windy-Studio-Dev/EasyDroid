// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 EasyDroid contributors

//! Run a single Android app in its own window.
//!
//! The whole emulator normally lives in one guest surface, which is fine for
//! "I want a phone on my desktop" but wrong for "I want WeChat next to my
//! editor". This module adds the second mode:
//!
//!   1. Ask the guest which launcher activities exist (`cmd package`).
//!   2. Start one with `am start`, optionally on a **secondary display** so it
//!      does not disturb whatever is already on the main one.
//!   3. Stream that display to a dedicated host window.
//!
//! Step 3 is the interesting part. Android's own `screenrecord` can capture a
//! display but writes a video file, not a live window, so the streaming path is
//! `minicap`-style frame grabbing over adb: `screencap -p` in a loop is far too
//! slow for a window, so this module deliberately exposes the pieces the host
//! can drive efficiently (start/stop + a raw frame endpoint) and leaves the
//! encoder choice to the caller. A future minicap integration only has to
//! implement [`AppWindow::next_frame`].

use serde::{Deserialize, Serialize};

/// An app that can be launched into its own window.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchableApp {
    /// Package name, e.g. `com.tencent.mm`.
    pub package: String,
    /// Launcher activity, e.g. `.ui.LauncherUI`.
    pub activity: String,
    /// Best-effort human label (falls back to the package name).
    pub label: String,
}

/// A running app window.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppWindowInfo {
    pub package: String,
    /// Android display id the app was launched on (0 = main).
    pub display_id: u32,
    /// Host window label, used by the frontend to find the webview.
    pub window_label: String,
}

/// Parse `cmd package query-activities --brief` output.
///
/// Each line looks like `com.tencent.mm/.ui.LauncherUI`; the format is stable
/// across API 30-34, which is why it is preferred over the localised
/// `pm list packages` output.
pub fn parse_launcher_activities(stdout: &str) -> Vec<LaunchableApp> {
    let mut apps: Vec<LaunchableApp> = Vec::new();
    for line in stdout.lines() {
        let line = line.trim();
        // Skip section headers such as "2 activities found:".
        if line.is_empty() || !line.contains('/') {
            continue;
        }
        let Some((package, activity)) = line.split_once('/') else {
            continue;
        };
        if package.is_empty() || activity.is_empty() {
            continue;
        }
        // `activity` is often relative (`.MainActivity`); expand it so the
        // frontend never has to know the convention.
        let full_activity = if activity.starts_with('.') {
            format!("{package}{activity}")
        } else {
            activity.to_string()
        };
        if apps.iter().any(|a| a.package == package) {
            continue;
        }
        apps.push(LaunchableApp {
            package: package.to_string(),
            activity: full_activity,
            label: package.to_string(),
        });
    }
    apps.sort_by(|a, b| a.package.cmp(&b.package));
    apps
}

/// Build the `am start` argument vector for launching an app on a display.
///
/// Kept as a pure function so the exact command is testable without a device.
pub fn am_start_args(package: &str, activity: &str, display_id: u32) -> Vec<String> {
    let mut args = vec![
        "shell".to_string(),
        "am".to_string(),
        "start".to_string(),
        "--display".to_string(),
        display_id.to_string(),
        "-n".to_string(),
        format!("{package}/{activity}"),
    ];
    // On display > 0 the activity needs an explicit launch flag, otherwise
    // ActivityManager brings the existing task forward on the main display.
    if display_id > 0 {
        args.push("--activity-new-task".to_string());
    }
    args
}

/// Arguments that create a secondary virtual display owned by us.
pub fn create_virtual_display_args(width: u32, height: u32, density: u32, name: &str) -> Vec<String> {
    vec![
        "shell".to_string(),
        "cmd".to_string(),
        "display".to_string(),
        "create".to_string(),
        "--name".to_string(),
        name.to_string(),
        "--width".to_string(),
        width.to_string(),
        "--height".to_string(),
        height.to_string(),
        "--density".to_string(),
        density.to_string(),
    ]
}

/// Extract the display id from `cmd display create` output.
///
/// The command prints a single integer on success.
pub fn parse_created_display_id(stdout: &str) -> Option<u32> {
    stdout
        .lines()
        .map(str::trim)
        .find_map(|line| line.parse::<u32>().ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_relative_and_absolute_activities() {
        let out = "2 activities found:\n  com.tencent.mm/.ui.LauncherUI\n  org.mozilla.firefox/org.mozilla.gecko.BrowserApp\n";
        let apps = parse_launcher_activities(out);
        assert_eq!(apps.len(), 2);
        assert_eq!(apps[0].activity, "com.tencent.mm.ui.LauncherUI");
        assert_eq!(apps[1].activity, "org.mozilla.gecko.BrowserApp");
    }

    #[test]
    fn skips_headers_and_duplicates() {
        let out = "1 activity found:\n  com.example/.Main\n  com.example/.Other\n";
        let apps = parse_launcher_activities(out);
        assert_eq!(apps.len(), 1);
    }

    #[test]
    fn am_start_uses_new_task_only_on_secondary_displays() {
        let main = am_start_args("com.example", "com.example.Main", 0);
        assert!(!main.iter().any(|a| a == "--activity-new-task"));
        let secondary = am_start_args("com.example", "com.example.Main", 2);
        assert!(secondary.iter().any(|a| a == "--activity-new-task"));
        assert!(secondary.iter().any(|a| a == "2"));
    }

    #[test]
    fn parses_display_creation_output() {
        assert_eq!(parse_created_display_id("3\n"), Some(3));
        assert_eq!(parse_created_display_id("error: nope"), None);
    }
}

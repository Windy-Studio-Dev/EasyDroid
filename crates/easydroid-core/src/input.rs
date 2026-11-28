// SPDX-License-Identifier: GPL-2.0-or-later
// Copyright (c) 2026 EasyDroid contributors

//! adb-backed input injection.
//!
//! The key overlay translates host input into Android gestures. Every gesture
//! goes through `adb shell input`, which is the same path MuMu-style mappers
//! use: it needs no agent inside the guest and works as soon as the device is
//! reachable.
//!
//! `adb shell input` costs a process spawn (~40 ms on Windows), which is too
//! slow for aiming or rapid taps. [`AdbInput`] therefore keeps one long-lived
//! `adb shell` process and writes commands to its stdin, which brings a tap
//! down to a single write.
//!
//! All values are numbers and validated keycode names; nothing user-supplied is
//! ever interpolated into a shell string.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::time::{Duration, Instant};

use crate::error::{CoreError, CoreResult};

/// One Android key event name (`KEYCODE_*`).
pub fn validate_keycode(keycode: &str) -> CoreResult<()> {
    let keycode = keycode.trim();
    if !keycode.starts_with("KEYCODE_")
        || keycode.len() > 48
        || !keycode
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
    {
        return Err(CoreError::InvalidConfig(
            "only Android KEYCODE_* names can be injected".into(),
        ));
    }
    Ok(())
}

/// Resolve the `adb` executable: `EASYDROID_ADB`, then `PATH`, then the usual
/// Android SDK platform-tools location.
pub fn resolve_adb() -> Option<PathBuf> {
    if let Ok(value) = std::env::var("EASYDROID_ADB") {
        let candidate = PathBuf::from(value);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    let name = if cfg!(windows) { "adb.exe" } else { "adb" };
    if let Some(found) = which(name) {
        return Some(found);
    }
    let mut roots: Vec<PathBuf> = Vec::new();
    for key in ["ANDROID_HOME", "ANDROID_SDK_ROOT", "LOCALAPPDATA"] {
        if let Ok(value) = std::env::var(key) {
            let base = PathBuf::from(value);
            roots.push(base.join("Android").join("Sdk"));
            roots.push(base.join("Sdk"));
            roots.push(base);
        }
    }
    for root in roots {
        let candidate = root.join("platform-tools").join(name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

fn which(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        let candidate = dir.join(name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

/// A point on the emulator surface, normalised to 0..1.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SurfacePoint {
    pub x: f32,
    pub y: f32,
}

impl SurfacePoint {
    pub fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }
}

/// A persistent `adb shell` session plus the serial it talks to.
#[derive(Debug, Default)]
pub struct AdbInput {
    adb: Option<PathBuf>,
    serial: String,
    shell: Option<Child>,
    stdin: Option<ChildStdin>,
}

impl AdbInput {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn adb_path(&self) -> Option<&Path> {
        self.adb.as_deref()
    }

    pub fn serial(&self) -> &str {
        &self.serial
    }

    /// Point the injector at a device. The shell is started lazily on the
    /// first gesture so a missing device costs nothing.
    pub fn set_target(&mut self, adb: PathBuf, serial: impl Into<String>) {
        let serial = serial.into();
        if self.serial != serial {
            self.reset();
        }
        self.adb = Some(adb);
        self.serial = serial;
    }

    pub fn reset(&mut self) {
        if let Some(mut child) = self.shell.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        self.stdin = None;
    }

    fn ensure_shell(&mut self) -> CoreResult<&mut ChildStdin> {
        if self.stdin.is_none() {
            let adb = self
                .adb
                .clone()
                .ok_or_else(|| CoreError::InvalidConfig("adb was not found".into()))?;
            let mut command = Command::new(adb);
            command
                .args(["-s", self.serial.as_str(), "shell"])
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null());
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                const CREATE_NO_WINDOW: u32 = 0x0800_0000;
                command.creation_flags(CREATE_NO_WINDOW);
            }
            let mut child = command.spawn().map_err(CoreError::Spawn)?;
            let stdin = child
                .stdin
                .take()
                .ok_or_else(|| CoreError::InvalidConfig("could not open adb shell stdin".into()))?;
            self.shell = Some(child);
            self.stdin = Some(stdin);
        }
        self.stdin
            .as_mut()
            .ok_or_else(|| CoreError::InvalidConfig("adb shell is unavailable".into()))
    }

    fn send(&mut self, line: &str) -> CoreResult<()> {
        let stdin = self.ensure_shell()?;
        stdin
            .write_all(line.as_bytes())
            .and_then(|()| stdin.write_all(b"\n"))
            .and_then(|()| stdin.flush())
            .map_err(|error| {
                // A dead shell must be recreated on the next gesture.
                self.reset();
                CoreError::InvalidConfig(format!("could not write to adb: {error}"))
            })
    }

    /// Tap at a normalised position (0..1 of the emulator surface).
    pub fn tap(&mut self, width: u32, height: u32, x: f32, y: f32) -> CoreResult<()> {
        let (px, py) = pixel(width, height, x, y);
        self.send(&format!("input tap {px} {py}"))
    }

    /// Swipe between two normalised positions.
    pub fn swipe(
        &mut self,
        width: u32,
        height: u32,
        from: SurfacePoint,
        to: SurfacePoint,
        duration_ms: u32,
    ) -> CoreResult<()> {
        let (px1, py1) = pixel(width, height, from.x, from.y);
        let (px2, py2) = pixel(width, height, to.x, to.y);
        let duration = duration_ms.clamp(20, 5000);
        self.send(&format!("input swipe {px1} {py1} {px2} {py2} {duration}"))
    }

    /// One Android key event.
    pub fn keyevent(&mut self, keycode: &str) -> CoreResult<()> {
        validate_keycode(keycode)?;
        self.send(&format!("input keyevent {}", keycode.trim()))
    }
}

impl Drop for AdbInput {
    fn drop(&mut self) {
        self.reset();
    }
}

/// Convert a normalised coordinate into a device pixel, clamped to the panel.
fn pixel(width: u32, height: u32, x: f32, y: f32) -> (u32, u32) {
    let w = width.max(1) as f32;
    let h = height.max(1) as f32;
    let px = (x.clamp(0.0, 1.0) * (w - 1.0)).round().max(0.0) as u32;
    let py = (y.clamp(0.0, 1.0) * (h - 1.0)).round().max(0.0) as u32;
    (px, py)
}

/// Run one adb query and return stdout, with a timeout enforced by polling.
pub fn adb_query(adb: &Path, args: &[&str], timeout: Duration) -> Option<String> {
    let mut command = Command::new(adb);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = command.spawn().ok()?;
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => {
                let mut buffer = Vec::new();
                if let Some(mut stdout) = child.stdout.take() {
                    use std::io::Read;
                    let _ = stdout.read_to_end(&mut buffer);
                }
                return Some(String::from_utf8_lossy(&buffer).trim().to_string());
            }
            Ok(Some(_)) => return None,
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(50));
            }
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
            Err(_) => return None,
        }
    }
}

/// True when `serial` appears as an online device in `adb devices`.
pub fn device_online(adb: &Path, serial: &str) -> bool {
    adb_query(adb, &["devices"], Duration::from_secs(5))
        .map(|text| {
            text.lines().any(|line| {
                line.split_whitespace()
                    .collect::<Vec<_>>()
                    .as_slice()
                    .first()
                    .is_some_and(|id| *id == serial)
                    && line.contains("device")
            })
        })
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalised_coordinates_map_into_pixels() {
        assert_eq!(pixel(1000, 500, 0.0, 0.0), (0, 0));
        assert_eq!(pixel(1000, 500, 1.0, 1.0), (999, 499));
        assert_eq!(pixel(1000, 500, 0.5, 0.5), (500, 250));
        // Out-of-range values are clamped instead of producing negative pixels.
        assert_eq!(pixel(1000, 500, -1.0, 2.0), (0, 499));
    }

    #[test]
    fn keycodes_are_validated_before_use() {
        assert!(validate_keycode("KEYCODE_BACK").is_ok());
        assert!(validate_keycode("KEYCODE_VOLUME_UP").is_ok());
        assert!(validate_keycode("back").is_err());
        assert!(validate_keycode("KEYCODE_BACK; rm -rf /").is_err());
        assert!(validate_keycode("").is_err());
    }
}

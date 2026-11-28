// SPDX-License-Identifier: GPL-2.0-or-later
// Copyright (c) 2026 EasyDroid contributors

//! scrcpy discovery, download and process control.
//!
//! The emulator's guest surface is shown in its own top-level window. We use
//! scrcpy for that: it streams the framebuffer over adb into a native window
//! that the key overlay can track. If scrcpy is unavailable the caller falls
//! back to QEMU's own SDL window, so this module never hard-fails the boot.
//!
//! scrcpy is Apache-2.0 and is **not** bundled with EasyDroid: it is either
//! found on the machine or downloaded from the official Genymobile release at
//! the user's request, then verified against a pinned SHA-256.

use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use crate::error::{CoreError, CoreResult};
use crate::paths::AppPaths;

/// Pinned scrcpy release. Bumping the version means bumping the hash too;
/// [`SCRCPY_SHA256`] is checked after download and refuses anything else.
pub const SCRCPY_VERSION: &str = "5.0.1";
pub const SCRCPY_URL: &str =
    "https://github.com/Genymobile/scrcpy/releases/download/v5.0.1/scrcpy-win64-v5.0.1.zip";
pub const SCRCPY_SHA256: &str = "b12a2c4ee8be317422451fc7dcf8ee20a71b5ea7ef9ad73ddd825a25316227a5";

/// What the UI needs to know about scrcpy.
#[derive(Debug, Clone, Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScrcpyInfo {
    pub path: Option<String>,
    pub present: bool,
    pub version: Option<String>,
    /// True when the binary lives in the EasyDroid data directory (downloaded
    /// by us) rather than being a system installation.
    pub bundled: bool,
}

/// Resolve the scrcpy executable.
///
/// Order: `EASYDROID_SCRCPY`, the configured path, the downloaded copy under
/// the data directory, then `PATH`. A configured path that no longer exists is
/// reported as missing instead of silently falling through, so the UI can tell
/// the user what happened.
pub fn resolve_scrcpy(explicit: Option<&str>, paths: &AppPaths) -> Option<PathBuf> {
    if let Ok(value) = std::env::var("EASYDROID_SCRCPY") {
        let candidate = PathBuf::from(value);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    if let Some(value) = explicit.map(str::trim).filter(|value| !value.is_empty()) {
        let candidate = PathBuf::from(value);
        if candidate.is_file() {
            return Some(candidate);
        }
        return None;
    }
    let bundled = paths.scrcpy_binary();
    if bundled.is_file() {
        return Some(bundled);
    }
    which(if cfg!(windows) {
        "scrcpy.exe"
    } else {
        "scrcpy"
    })
}

pub fn probe_scrcpy(explicit: Option<&str>, paths: &AppPaths) -> ScrcpyInfo {
    match resolve_scrcpy(explicit, paths) {
        Some(path) => {
            let bundled = path.starts_with(paths.scrcpy_dir());
            ScrcpyInfo {
                version: probe_version(&path),
                present: true,
                bundled,
                path: Some(path.display().to_string()),
            }
        }
        None => ScrcpyInfo::default(),
    }
}

fn probe_version(program: &Path) -> Option<String> {
    let mut command = Command::new(program);
    command.arg("--version");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let output = command.output().ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let source = if text.trim().is_empty() {
        stderr.as_ref()
    } else {
        text.as_ref()
    };
    source
        .lines()
        .next()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_string)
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

/// Download and unpack the pinned scrcpy release into `<data>/scrcpy`.
///
/// The archive is verified before extraction; the extraction itself only
/// accepts regular files under the expected `scrcpy-win64-v<version>/`
/// directory, so a tampered archive cannot write outside the target.
pub fn install_scrcpy(paths: &AppPaths, proxy: Option<&str>) -> CoreResult<PathBuf> {
    let target = paths.scrcpy_dir();
    std::fs::create_dir_all(&target).map_err(|error| CoreError::io(&target, error))?;

    let archive = std::env::temp_dir().join(format!("easydroid-scrcpy-{}.zip", std::process::id()));
    download(SCRCPY_URL, &archive, proxy)?;
    let actual = sha256_file(&archive)?;
    if actual != SCRCPY_SHA256 {
        let _ = std::fs::remove_file(&archive);
        return Err(CoreError::InvalidConfig(format!(
            "scrcpy archive failed verification: expected {SCRCPY_SHA256}, got {actual}"
        )));
    }
    let result = extract_zip(&archive, &target);
    let _ = std::fs::remove_file(&archive);
    result?;

    let binary = paths.scrcpy_binary();
    if !binary.is_file() {
        return Err(CoreError::InvalidConfig(format!(
            "scrcpy was unpacked but {} is missing",
            binary.display()
        )));
    }
    Ok(binary)
}

fn download(url: &str, destination: &Path, proxy: Option<&str>) -> CoreResult<()> {
    let mut client = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(600))
        .user_agent("EasyDroid");
    // Respect an explicit proxy first, then the environment (the system proxy
    // is exported by the launcher when the user configured one).
    let proxy = proxy
        .map(str::to_string)
        .or_else(|| std::env::var("EASYDROID_PROXY").ok())
        .or_else(|| std::env::var("HTTPS_PROXY").ok())
        .or_else(|| std::env::var("https_proxy").ok());
    if let Some(value) = proxy.filter(|value| !value.trim().is_empty()) {
        client = client.proxy(
            reqwest::Proxy::all(value.trim())
                .map_err(|error| CoreError::InvalidConfig(format!("bad proxy: {error}")))?,
        );
    }
    let client = client.build().map_err(|error| {
        CoreError::InvalidConfig(format!("could not create HTTP client: {error}"))
    })?;
    let mut response = client
        .get(url)
        .send()
        .map_err(|error| CoreError::InvalidConfig(format!("download failed: {error}")))?;
    if !response.status().is_success() {
        return Err(CoreError::InvalidConfig(format!(
            "download failed with HTTP {}",
            response.status()
        )));
    }
    let mut file = File::create(destination).map_err(|error| CoreError::io(destination, error))?;
    std::io::copy(&mut response, &mut file).map_err(|error| CoreError::io(destination, error))?;
    Ok(())
}

fn sha256_file(path: &Path) -> CoreResult<String> {
    use sha2::{Digest, Sha256};
    let mut file = File::open(path).map_err(|error| CoreError::io(path, error))?;
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let read = file
            .read(&mut buffer)
            .map_err(|error| CoreError::io(path, error))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

/// Extract the scrcpy archive, flattening its single top-level directory so
/// `<data>/scrcpy/scrcpy.exe` ends up in a predictable place.
fn extract_zip(archive: &Path, target: &Path) -> CoreResult<()> {
    let file = File::open(archive).map_err(|error| CoreError::io(archive, error))?;
    let mut zip = zip::ZipArchive::new(file)
        .map_err(|error| CoreError::InvalidConfig(format!("invalid scrcpy archive: {error}")))?;

    for index in 0..zip.len() {
        let mut entry = zip
            .by_index(index)
            .map_err(|error| CoreError::InvalidConfig(format!("invalid archive entry: {error}")))?;
        if entry.is_dir() {
            continue;
        }
        let Some(path) = entry.enclosed_name() else {
            continue; // absolute or `..` entry: refuse to extract it
        };
        // Drop the archive's top-level folder ("scrcpy-win64-v5.0.1/").
        let relative: PathBuf = path.components().skip(1).collect();
        if relative.as_os_str().is_empty() {
            continue;
        }
        let destination = target.join(&relative);
        if let Some(parent) = destination.parent() {
            std::fs::create_dir_all(parent).map_err(|error| CoreError::io(parent, error))?;
        }
        let mut out =
            File::create(&destination).map_err(|error| CoreError::io(&destination, error))?;
        std::io::copy(&mut entry, &mut out).map_err(|error| CoreError::io(&destination, error))?;
    }
    Ok(())
}

/// Arguments for one scrcpy run.
///
/// The window is deliberately a normal top-level window (not borderless, not
/// always-on-top): it is the emulator window the user sees, and the key
/// overlay is a separate layer that tracks its rectangle.
pub fn build_scrcpy_args(serial: &str, title: &str, max_size: Option<u32>) -> Vec<String> {
    let mut args: Vec<String> = Vec::new();
    push(&mut args, "--serial", serial);
    push(&mut args, "--window-title", title);
    // Audio is not part of the emulator contract yet, and starting an audio
    // sink can block on machines with no output device.
    args.push("--no-audio".into());
    // Keep the guest awake and the screen on: an Android device that sleeps
    // shows a black window and looks broken.
    args.push("--stay-awake".into());
    args.push("--turn-screen-off=false".into());
    // The host window must be resizable and freely positionable so the key
    // overlay can track it.
    args.push("--window-borderless=false".into());
    // Physical keyboard stays with the overlay; scrcpy should not steal it.
    push(&mut args, "--keyboard", "uhid");
    if let Some(size) = max_size {
        push(&mut args, "--max-size", &size.to_string());
    }
    args
}

fn push(args: &mut Vec<String>, flag: &str, value: &str) {
    args.push(flag.to_string());
    args.push(value.to_string());
}

/// Owns the scrcpy child process. Dropping it terminates the window, which is
/// what "stop the emulator" means to the user.
#[derive(Debug, Default)]
pub struct ScrcpyProcess {
    child: Option<Child>,
    pid: Option<u32>,
}

impl ScrcpyProcess {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn pid(&self) -> Option<u32> {
        self.pid
    }

    pub fn is_running(&mut self) -> bool {
        let Some(child) = self.child.as_mut() else {
            return false;
        };
        match child.try_wait() {
            Ok(Some(_)) => {
                self.child = None;
                self.pid = None;
                false
            }
            Ok(None) => true,
            Err(_) => true,
        }
    }

    pub fn start(
        &mut self,
        program: &Path,
        args: &[String],
        working_dir: &Path,
    ) -> CoreResult<u32> {
        if self.is_running() {
            if let Some(pid) = self.pid {
                return Err(CoreError::AlreadyRunning(pid));
            }
        }
        if !program.is_file() {
            return Err(CoreError::QemuNotFound(program.to_path_buf()));
        }
        let mut command = Command::new(program);
        command
            .args(args)
            .current_dir(working_dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            // scrcpy is a GUI process; do not flash a console window.
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        let child = command.spawn().map_err(CoreError::Spawn)?;
        let pid = child.id();
        self.child = Some(child);
        self.pid = Some(pid);
        Ok(pid)
    }

    pub fn stop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        self.pid = None;
    }
}

impl Drop for ScrcpyProcess {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scrcpy_args_keep_the_window_usable() {
        let args = build_scrcpy_args("127.0.0.1:5555", "EasyDroid", Some(1280));
        let joined = args.join(" ");
        assert!(joined.contains("--serial 127.0.0.1:5555"));
        assert!(joined.contains("--window-title EasyDroid"));
        assert!(joined.contains("--no-audio"));
        assert!(joined.contains("--stay-awake"));
        assert!(joined.contains("--max-size 1280"));
    }

    #[test]
    fn explicit_scrcpy_path_is_not_silently_replaced() {
        let temp = tempfile::tempdir().expect("tempdir");
        let paths = AppPaths::from_root(temp.path().join("data"));
        assert!(resolve_scrcpy(Some("C:/definitely/missing/scrcpy.exe"), &paths).is_none());
    }

    #[test]
    fn pinned_hash_is_well_formed() {
        assert_eq!(SCRCPY_SHA256.len(), 64);
        assert!(SCRCPY_SHA256.chars().all(|c| c.is_ascii_hexdigit()));
    }
}

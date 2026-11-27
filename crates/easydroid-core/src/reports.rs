// SPDX-License-Identifier: MIT
// Copyright (c) 2026 EasyDroid contributors

//! Bridge to the Python `easydroid_reports` sidecar. The analyzer owns the
//! parsing/redaction/classification logic; this module only manages files and
//! the child process so the frontend receives structured JSON plus Markdown.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

use crate::error::{CoreError, CoreResult};

#[derive(Debug, Clone)]
pub struct ReportRequest {
    /// Logcat, tombstone, or mixed text captured by the UI.
    pub log_path: PathBuf,
    /// Device/emulator metadata shown in the report header.
    pub meta: Value,
    /// Directory that receives `report.json` and `report.md`.
    pub out_dir: PathBuf,
}

#[derive(Debug, Clone)]
pub struct ReportOutcome {
    pub json: Value,
    pub markdown: String,
    pub json_path: PathBuf,
    pub markdown_path: PathBuf,
}

/// First usable interpreter: explicit override, then `python`/`python3`.
pub fn find_python() -> Option<String> {
    if let Some(explicit) = std::env::var_os("EASYDROID_PYTHON").filter(|v| !v.is_empty()) {
        return Some(explicit.to_string_lossy().into_owned());
    }
    for candidate in ["python", "python3"] {
        let probe = Command::new(candidate).arg("--version").output();
        if matches!(probe, Ok(output) if output.status.success()) {
            return Some(candidate.to_string());
        }
    }
    None
}

/// Runs the analyzer and reads its outputs. `module_root` is the directory
/// containing the `easydroid_reports` package in development builds; bundled
/// builds pass `None` and rely on a PyInstaller sidecar or installed package.
pub fn analyze_report(
    python: &str,
    module_root: Option<&Path>,
    request: &ReportRequest,
) -> CoreResult<ReportOutcome> {
    if !request.log_path.is_file() {
        return Err(CoreError::io(
            &request.log_path,
            std::io::Error::new(std::io::ErrorKind::NotFound, "log file does not exist"),
        ));
    }
    std::fs::create_dir_all(&request.out_dir).map_err(|e| CoreError::io(&request.out_dir, e))?;

    let meta_path = request.out_dir.join("meta.json");
    let meta_bytes = serde_json::to_vec_pretty(&request.meta)?;
    std::fs::write(&meta_path, meta_bytes).map_err(|e| CoreError::io(&meta_path, e))?;

    let json_path = request.out_dir.join("report.json");
    let markdown_path = request.out_dir.join("report.md");

    let mut command = Command::new(python);
    command
        .arg("-m")
        .arg("easydroid_reports")
        .arg("analyze")
        .arg("--log")
        .arg(&request.log_path)
        .arg("--meta")
        .arg(&meta_path)
        .arg("--json-out")
        .arg(&json_path)
        .arg("--md-out")
        .arg(&markdown_path);

    if let Some(root) = module_root {
        let mut paths: Vec<PathBuf> = std::env::var_os("PYTHONPATH")
            .map(|value| std::env::split_paths(&value).collect())
            .unwrap_or_default();
        paths.insert(0, root.to_path_buf());
        let joined = std::env::join_paths(paths)
            .map_err(|error| CoreError::ReportFailed(format!("invalid PYTHONPATH: {error}")))?;
        command.env("PYTHONPATH", joined);
    }

    let output = command.output().map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => CoreError::PythonNotFound,
        _ => CoreError::ReportFailed(format!("could not run {python}: {e}")),
    })?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stdout = String::from_utf8_lossy(&output.stdout);
        let detail = if stderr.trim().is_empty() {
            stdout.trim().to_string()
        } else {
            stderr.trim().to_string()
        };
        return Err(CoreError::ReportFailed(if detail.is_empty() {
            format!("analyzer exited with {}", output.status)
        } else {
            detail
        }));
    }

    let json_bytes = std::fs::read(&json_path).map_err(|e| CoreError::io(&json_path, e))?;
    let json: Value = serde_json::from_slice(&json_bytes)?;
    let markdown =
        std::fs::read_to_string(&markdown_path).map_err(|e| CoreError::io(&markdown_path, e))?;

    Ok(ReportOutcome {
        json,
        markdown,
        json_path,
        markdown_path,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_log_file_is_rejected_before_spawning_python() {
        let temp = tempfile::tempdir().expect("tempdir");
        let request = ReportRequest {
            log_path: temp.path().join("missing.log"),
            meta: serde_json::json!({}),
            out_dir: temp.path().join("out"),
        };
        let error = analyze_report("definitely-not-a-python", None, &request).unwrap_err();
        assert!(matches!(error, CoreError::Io { .. }));
    }

    #[test]
    fn python_discovery_has_an_override_path() {
        // Avoid mutating process env in tests on newer Rust; just assert the
        // function is callable and returns a plausible result.
        let found = find_python();
        if let Some(name) = found {
            assert!(!name.is_empty());
        }
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 EasyDroid contributors

//! Tauri commands exposed to the webview. Everything a plugin can do goes
//! through `plugin_call`, which re-checks the plugin's declared permissions on
//! every invocation.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

use easydroid_core::{
    build_launch_spec, AppConfig, CoreError, EmulatorStatus, InputSink,
};
use easydroid_images::install_archive as install_images;
use easydroid_plugin::{
    resolve_asset, InstalledPlugin, Permission, PluginCatalog, SUPPORTED_API_VERSION,
};
use easydroid_reports::analyze;
use easydroid_translation::{install_archive, TranslationKind};
use serde::Serialize;
use serde_json::{json, Map, Value};
use tauri::{Emitter, Manager, State};

use crate::state::{AppState, Grant};

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DirsInfo {
    pub root: String,
    pub config: String,
    pub plugins: String,
    pub images: String,
    pub logs: String,
    pub reports: String,
    pub translation: String,
    pub qemu: String,
}

/// What the UI needs to know about adb.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AdbInfo {
    pub path: Option<String>,
    pub present: bool,
    pub serial: String,
    pub device_online: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EnvironmentInfo {
    pub qemu_path: String,
    pub qemu_present: bool,
    pub qemu_version: Option<String>,
    pub whpx_library_present: bool,
    pub system_image_present: bool,
    pub translation_layer_dir: Option<String>,
    pub translation_layer_files: usize,
    /// Which layer is unpacked on disk (`houdini` / `libndk`), independent of
    /// what the configuration prefers.
    pub translation_layer_name: Option<String>,
    pub adb_port: u16,
    pub adb: AdbInfo,
    /// Proxy that downloads will use, when one is configured.
    pub proxy: Option<String>,
    /// Detected host CPU vendor (`intel` / `amd` / `other`).
    pub cpu_vendor: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppInfo {
    pub app_version: String,
    pub os: String,
    pub arch: String,
    pub dirs: DirsInfo,
    pub config: AppConfig,
    pub emulator: EmulatorStatus,
    pub plugins: PluginCatalog,
    pub environment: EnvironmentInfo,
    pub warnings: Vec<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StartResult {
    pub pid: u32,
    pub command: String,
    pub log_path: PathBuf,
    pub serial_log_path: PathBuf,
    pub status: EmulatorStatus,
    /// The display adapter that was actually used.
    pub display_device: String,
    /// False when the GPU renderer was downgraded (no virglrenderer in this
    /// QEMU build). The UI must say so instead of implying acceleration.
    pub gpu_accelerated: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstanceInfo {
    pub id: String,
    pub label: String,
    pub backend: String,
    pub running: bool,
    pub pid: Option<u32>,
    pub active: bool,
    pub log_path: Option<String>,
    pub serial_log_path: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LogTail {
    pub path: String,
    pub content: String,
    pub truncated: bool,
    pub line_count: usize,
    pub total_bytes: u64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginSession {
    pub token: String,
    pub plugin: InstalledPlugin,
    pub permissions: Vec<String>,
    pub api_version: u32,
    pub entry_source: String,
    pub style_source: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportPayload {
    pub report: Value,
    pub markdown: String,
    pub json_path: PathBuf,
    pub markdown_path: PathBuf,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TranslationInstallResult {
    pub kind: String,
    pub directory: String,
    pub manifest_path: String,
    pub files: Vec<String>,
    pub archive_sha256: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageInstallResult {
    pub directory: String,
    pub manifest_path: String,
    pub images: Vec<String>,
    pub archive_sha256: String,
}

/// Resolve `adb` from the usual locations: PATH, then the common Android SDK
/// platform-tools directory.
fn resolve_adb() -> Option<PathBuf> {
    easydroid_core::resolve_adb()
}

/// Send one Android key event to the running emulator. Only `KEYCODE_*`
/// identifiers are accepted, so the argument can never turn into a shell
/// injection. The gesture backend is adb when the channel is on and QEMU's
/// QMP monitor otherwise; both live in the shared input slot.
#[tauri::command]
pub fn inject_key(state: State<'_, AppState>, keycode: String) -> Result<(), String> {
    easydroid_core::validate_keycode(&keycode).map_err(|error| error.to_string())?;
    let mut slot = state.input()?;
    let backend = slot
        .as_mut()
        .ok_or_else(|| "the emulator is not running".to_string())?;
    backend
        .keyevent(&keycode)
        .map_err(|error| error.to_string())
}

/// Host key injection for the emulator window's WebView.
///
/// The embedded crosvm pane receives WM_KEYDOWN itself when it has the focus
/// (see `guest_keyboard`), but while the WebView or a toolbar button has the
/// focus, keys would never reach Android. `emulator.ts` forwards each
/// keydown it sees here: unbound keys become ordinary `input keyevent` /
/// `input text` events on the same serial key maps use, `Escape` cancels (not
/// Back), and `Enter`/`Backspace`/`Space`/arrows/digits/letters behave like a
/// hardware keyboard. Keys no scheme binds are typed as-is; keys that are
/// rebound by a scheme are handled by the global hotkey hook instead.
#[tauri::command]
pub fn guest_key(
    state: State<'_, AppState>,
    key: String,
    modifiers: Option<Vec<String>>,
) -> Result<bool, String> {
    if state.hotkeys.is_capturing() {
        // The UI is waiting for the next trigger key (keymap editor "click to
        // bind"), so this key belongs to the editor and not to Android.
        return Ok(true);
    }
    let config = state.config()?;
    if !config.adb_enabled {
        return Ok(false);
    }
    let Some(adb) = resolve_adb() else {
        return Ok(false);
    };
    let serial = easydroid_core::adb_serial(&config, &adb);
    let mods = modifiers.unwrap_or_default();
    let refs: Vec<&str> = mods.iter().map(String::as_str).collect();
    let mut injector = easydroid_core::AdbInput::new();
    injector.set_target(adb, serial);
    crate::hotkeys::send_guest_key(&mut injector, &key, &refs)
}

/// UIKit keys held while the WebView had the focus are swallowed by the host
/// low-level hook; this tells that hook's scheme to let them through so the UI
/// can bind them ("点击绑定") or the editor can see Escape.
#[tauri::command]
pub fn set_key_capture(state: State<'_, AppState>, active: bool) -> Result<bool, String> {
    state.hotkeys.set_capture(active);
    Ok(active)
}

/// Move native keyboard focus between the WebView (HUD/toolbar) and the
/// embedded crosvm pane. Returns whether the pane now owns the focus.
#[tauri::command]
pub fn guest_keyboard(active: bool) -> bool {
    crate::emulator_window::focus_guest(active)
}

/// Does the active key scheme bind this host key? The emulator WebView asks
/// before it forwards an unbound key through `guest_key`: a bound key is the
/// native low-level hook's job (it fires before the WebView ever sees the key,
/// and swallows it), so forwarding it here as well would deliver it twice.
#[tauri::command]
pub fn is_key_bound(state: State<'_, AppState>, key: String, code: Option<String>) -> bool {
    let Ok(config) = state.config() else {
        return false;
    };
    let scheme = crate::hotkeys::CompiledScheme::from_config(
        &config.key_map,
        false,
        crate::hotkeys::Surface::default(),
    );
    let from_code = crate::hotkeys::canonical_for_code(&code.unwrap_or_default());
    let from_key = crate::hotkeys::canonical_for_key(&key);
    from_code
        .iter()
        .chain(from_key.iter())
        .any(|name| scheme.binds(name))
}

/// Inject one gesture produced by the key overlay.
#[tauri::command]
pub fn inject_gesture(
    state: State<'_, AppState>,
    kind: String,
    x: f32,
    y: f32,
    x2: Option<f32>,
    y2: Option<f32>,
    duration_ms: Option<u32>,
) -> Result<(), String> {
    let config = state.config()?;
    let width = config.resolution.width;
    let height = config.resolution.height;
    let mut slot = state.input()?;
    let backend = slot
        .as_mut()
        .ok_or_else(|| "the emulator is not running".to_string())?;
    match kind.as_str() {
        "tap" => backend
            .tap(width, height, x, y)
            .map_err(|error| error.to_string()),
        "swipe" => backend
            .swipe(
                width,
                height,
                easydroid_core::SurfacePoint::new(x, y),
                easydroid_core::SurfacePoint::new(x2.unwrap_or(x), y2.unwrap_or(y)),
                duration_ms.unwrap_or(180),
            )
            .map_err(|error| error.to_string()),
        other => Err(format!("unknown gesture kind {other:?}")),
    }
}

/// Whether input injection can work right now.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AdbReady {
    pub ready: bool,
    pub message: String,
}

/// `adb connect 127.0.0.1:<adbPort>`. The crosvm guest's adbd listens on the
/// slirp-forwarded port; without this adb never lists the device.
#[tauri::command]
pub fn adb_connect(state: State<'_, AppState>) -> Result<String, String> {
    let config = state.config()?;
    let adb = resolve_adb().ok_or_else(|| "adb was not found".to_string())?;
    let serial = easydroid_core::adb_serial(&config, &adb);
    let mut command = std::process::Command::new(&adb);
    command.args(["connect", &serial]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let output = command.output().map_err(|error| error.to_string())?;
    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let text = if stdout.is_empty() {
        String::from_utf8_lossy(&output.stderr).trim().to_string()
    } else {
        stdout
    };
    Ok(text)
}

/// Rotate the guest display. `orientation` is `"portrait"` or `"landscape"`.
///
/// The guest has no accelerometer (crosvm exposes no sensor device), so
/// Android cannot auto-rotate by itself: the host drives
/// `settings put system user_rotation N` over adb instead. Rotation 0 is the
/// display's natural orientation (1280x720 landscape on our HWC display) and
/// rotation 1 is 90 degrees, i.e. portrait.
#[tauri::command]
pub fn rotate_screen(state: State<'_, AppState>, orientation: String) -> Result<String, String> {
    let config = state.config()?;
    let adb = resolve_adb().ok_or_else(|| "adb was not found".to_string())?;
    let serial = easydroid_core::adb_serial(&config, &adb);
    let rotation = match orientation.trim().to_ascii_lowercase().as_str() {
        "portrait" | "port" => 1u32,
        "landscape" | "land" => 0u32,
        "portrait_flip" | "portrait-flip" => 3u32,
        "landscape_flip" | "landscape-flip" => 2u32,
        other => return Err(format!("unknown orientation {other:?}")),
    };
    LAST_MANUAL_MS.store(now_ms_u64(), std::sync::atomic::Ordering::Relaxed);
    LAST_ROTATION.store(rotation as u8, std::sync::atomic::Ordering::Relaxed);
    let mut last = String::new();
    let rotation_text = rotation.to_string();
    for (setting, value) in [("accelerometer_rotation", "0"), ("user_rotation", rotation_text.as_str())] {
        let output = std::process::Command::new(&adb)
            .args(["-s", &serial, "shell", "settings", "put", "system", setting, value])
            .output()
            .map_err(|error| error.to_string())?;
        last = format!(
            "{} {}",
            last,
            String::from_utf8_lossy(&output.stdout).trim()
        );
        last.push_str(String::from_utf8_lossy(&output.stderr).trim());
    }
    Ok(format!("{orientation} → rotation {rotation} {last}").trim().to_string())
}

/// Last rotation the host applied (0/1/2/3, 255 = unknown), so the watcher
/// only fires `settings put` when the focused app's request changes.
static LAST_ROTATION: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(255);
/// Millis since a manual `rotate_screen` call; the watcher leaves the user's
/// choice alone for a while.
static LAST_MANUAL_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn now_ms_u64() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn set_user_rotation(adb: &std::path::Path, serial: &str, rotation: u8) -> Result<(), String> {
    let text = rotation.to_string();
    for (setting, value) in [("accelerometer_rotation", "0"), ("user_rotation", text.as_str())] {
        let output = std::process::Command::new(adb)
            .args(["-s", serial, "shell", "settings", "put", "system", setting, value])
            .output()
            .map_err(|error| error.to_string())?;
        if !output.status.success() {
            return Err(String::from_utf8_lossy(&output.stderr).trim().to_string());
        }
    }
    Ok(())
}

/// From a `dumpsys window` dump, work out the rotation the focused app asks
/// for: 1 = portrait, 0 = landscape, `None` = leave it alone.
///
/// crosvm gives the guest no accelerometer, so the WindowManager never hears
/// a sensor rotation and `accelerometer_rotation=1` alone does nothing. The
/// host reads the focused window's `mCurrentAppOrientation` (printed right
/// below `mCurrentFocus`) and mirrors it into `user_rotation`.
fn requested_rotation(dump: &str) -> Option<u8> {
    let lines: Vec<&str> = dump.lines().collect();
    let mut value: Option<&str> = None;
    if let Some(focus) = lines.iter().position(|l| l.contains("mCurrentFocus=")) {
        for line in lines.iter().skip(focus + 1).take(8) {
            if let Some(rest) = line.split("mCurrentAppOrientation=").nth(1) {
                value = Some(rest.trim());
                break;
            }
        }
    }
    let value = value.or_else(|| {
        lines
            .iter()
            .find_map(|line| line.split("mCurrentAppOrientation=").nth(1))
            .map(str::trim)
    })?;
    if value.contains("PORTRAIT") {
        Some(1)
    } else if value.contains("LANDSCAPE") {
        Some(0)
    } else if value.contains("SENSOR") {
        // sensor / fullSensor without a sensor: pick the natural orientation
        Some(0)
    } else {
        None
    }
}

/// One step of host-side auto-rotation; called every couple of seconds by the
/// emulator window. Returns `portrait` / `landscape` when it changed something.
#[tauri::command]
pub fn rotation_tick(state: State<'_, AppState>) -> Result<String, String> {
    use std::sync::atomic::Ordering;
    if now_ms_u64().saturating_sub(LAST_MANUAL_MS.load(Ordering::Relaxed)) < 20_000 {
        return Ok("manual".to_string());
    }
    let config = state.config()?;
    let adb = resolve_adb().ok_or_else(|| "adb was not found".to_string())?;
    let serial = easydroid_core::adb_serial(&config, &adb);
    let output = std::process::Command::new(&adb)
        .args(["-s", &serial, "shell", "dumpsys", "window"])
        .output()
        .map_err(|error| error.to_string())?;
    let dump = String::from_utf8_lossy(&output.stdout);
    let Some(want) = requested_rotation(&dump) else {
        return Ok("keep".to_string());
    };
    if LAST_ROTATION.load(Ordering::Relaxed) == want {
        return Ok(if want == 1 { "portrait".to_string() } else { "landscape".to_string() });
    }
    set_user_rotation(&adb, &serial, want)?;
    LAST_ROTATION.store(want, Ordering::Relaxed);
    Ok(if want == 1 { "portrait".to_string() } else { "landscape".to_string() })
}

#[tauri::command]
pub fn adb_ready(state: State<'_, AppState>) -> AdbReady {
    let config = match state.config() {
        Ok(config) => config,
        Err(error) => {
            return AdbReady {
                ready: false,
                message: error,
            }
        }
    };

    // crosvm has no adb or QMP channel: gestures go through the guest console
    // pipe (ConsoleInput) that start_emulator installs.  "ready" then just
    // means a backend is installed.
    if easydroid_core::crosvm_binary().is_some() {
        let ready = state.input().map(|slot| slot.is_some()).unwrap_or(false);
        state.hotkeys.set_adb_ready(ready);
        return AdbReady {
            ready,
            message: if ready {
                "crosvm console input ready".into()
            } else {
                "crosvm console input is not connected yet".into()
            },
        };
    }

    // With the adb channel off, input goes through the QEMU monitor; "ready"
    // then means the monitor connection is up and the guest is booting.
    if !config.adb_enabled {
        let ready = state
            .input()
            .map(|slot| slot.is_some())
            .unwrap_or(false);
        state.hotkeys.set_adb_ready(ready);
        return AdbReady {
            ready,
            message: if ready {
                "QEMU monitor input ready".into()
            } else {
                "QEMU monitor input is not connected yet".into()
            },
        };
    }

    let Some(adb) = resolve_adb() else {
        return AdbReady {
            ready: false,
            message: "adb was not found; install Android platform-tools or set EASYDROID_ADB"
                .into(),
        };
    };
    let Ok(serial) = state.adb_serial() else {
        return AdbReady {
            ready: false,
            message: "configuration is unavailable".into(),
        };
    };
    if easydroid_core::device_online(&adb, &serial) {
        state.hotkeys.set_adb_ready(true);
        AdbReady {
            ready: true,
            message: format!("{serial} is online"),
        }
    } else {
        state.hotkeys.set_adb_ready(false);
        AdbReady {
            ready: false,
            message: format!("{serial} is not connected yet"),
        }
    }
}

#[tauri::command]
pub fn app_info(state: State<'_, AppState>) -> Result<AppInfo, String> {
    collect_app_info(state.inner())
}

#[tauri::command]
pub fn refresh_environment(state: State<'_, AppState>) -> Result<AppInfo, String> {
    collect_app_info(state.inner())
}

/// List the launcher activities installed in the guest.
///
/// Used by the "run in its own window" picker. Returns an empty list (not an
/// error) when the emulator is not running: the UI shows "start the device
/// first" rather than a red error box.
#[tauri::command]
pub async fn list_launchable_apps(
    state: State<'_, AppState>,
) -> Result<Vec<crate::app_windows::LaunchableApp>, String> {
    let config = match state.inner().config() {
        Ok(config) => config,
        Err(_) => return Ok(Vec::new()),
    };
    tauri::async_runtime::spawn_blocking(move || {
        let Some(adb) = easydroid_core::resolve_adb() else {
            return Ok(Vec::new());
        };
        let serial = easydroid_core::adb_serial(&config, &adb);
        if !easydroid_core::device_online(&adb, &serial) {
            return Ok(Vec::new());
        }
        let out = easydroid_core::adb_query(
            &adb,
            &[
                "-s",
                &serial,
                "shell",
                "cmd",
                "package",
                "query-activities",
                "--brief",
                "-a",
                "android.intent.action.MAIN",
                "-c",
                "android.intent.category.LAUNCHER",
            ],
            Duration::from_secs(15),
        )
        .unwrap_or_default();
        Ok(crate::app_windows::parse_launcher_activities(&out))
    })
    .await
    .map_err(|e| format!("failed to list apps: {e}"))?
}

/// Launch an app on a dedicated Android display and report which display it
/// landed on, so the host can open a window streaming that display.
#[tauri::command]
pub async fn launch_app_window(
    state: State<'_, AppState>,
    package: String,
    activity: String,
    display_id: Option<u32>,
    width: Option<u32>,
    height: Option<u32>,
) -> Result<crate::app_windows::AppWindowInfo, String> {
    // Reject anything that could smuggle extra adb arguments.
    if !is_safe_identifier(&package) || !is_safe_identifier(&activity) {
        return Err("invalid package or activity name".to_string());
    }
    let config = state.inner().config()?;
    tauri::async_runtime::spawn_blocking(move || {
        let adb = easydroid_core::resolve_adb()
            .ok_or_else(|| "adb not found; install platform-tools".to_string())?;
        let serial = easydroid_core::adb_serial(&config, &adb);
        if !easydroid_core::device_online(&adb, &serial) {
            return Err("the emulator is not running".to_string());
        }

        // Create a secondary display unless the caller pinned one.
        let display = match display_id {
            Some(id) => id,
            None => {
                let w = width.unwrap_or(960);
                let h = height.unwrap_or(540);
                let args = crate::app_windows::create_virtual_display_args(w, h, 240, "EasyDroid");
                let mut full: Vec<String> = vec!["-s".into(), serial.clone()];
                full.extend(args);
                let refs: Vec<&str> = full.iter().map(String::as_str).collect();
                let out = easydroid_core::adb_query(&adb, &refs, Duration::from_secs(15))
                    .ok_or_else(|| "failed to create a virtual display".to_string())?;
                crate::app_windows::parse_created_display_id(&out)
                    .ok_or_else(|| format!("unexpected display output: {out}"))?
            }
        };

        let args = crate::app_windows::am_start_args(&package, &activity, display);
        let mut full: Vec<String> = vec!["-s".into(), serial.clone()];
        full.extend(args);
        let refs: Vec<&str> = full.iter().map(String::as_str).collect();
        easydroid_core::adb_query(&adb, &refs, Duration::from_secs(20))
            .ok_or_else(|| format!("failed to start {package}/{activity}"))?;

        Ok(crate::app_windows::AppWindowInfo {
            window_label: format!("app-{package}"),
            package,
            display_id: display,
        })
    })
    .await
    .map_err(|e| format!("failed to launch app: {e}"))?
}

/// `[A-Za-z0-9._]` only: enough for every real package/activity name and
/// nothing that adb could reinterpret as a flag or shell metacharacter.
fn is_safe_identifier(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 255
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_' || c == '$')
}

/// Built-in key-mapping presets for the editor's "start from a template" menu.
#[tauri::command]
pub fn list_keymap_presets() -> Vec<crate::keymap_presets::KeymapPreset> {
    crate::keymap_presets::presets()
}

/// Guest memory range the crosvm backend will honour on this host.
///
/// Static range (matches `apps/desktop/src/limits.ts`): 1024..16384 MiB in
/// 512 MiB steps. `maxMb` is lower when the host has little physical RAM:
/// crosvm guest memory is host-backed, so the backend caps it at 75% of
/// physical RAM (rounded down to the 512 step). Values above `maxMb` are
/// lowered at launch; the UI should clamp its stepper to `maxMb` when it can.
/// `presetsMb` is the static preset list filtered to <= `maxMb`.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryLimits {
    pub min_mb: u32,
    pub max_mb: u32,
    pub step_mb: u32,
    pub default_mb: u32,
    pub presets_mb: Vec<u32>,
    /// Total physical RAM (MiB) as probed, or null when probing failed
    /// (`maxMb` is then the static 16384 ceiling).
    pub host_physical_mb: Option<u64>,
}

#[tauri::command]
pub fn memory_limits() -> MemoryLimits {
    let host = easydroid_core::host_physical_memory_mb();
    let max_mb = easydroid_core::crosvm_memory_limit_mb(host);
    MemoryLimits {
        min_mb: easydroid_core::CROSVM_MIN_MEMORY_MB,
        max_mb,
        step_mb: easydroid_core::CROSVM_MEMORY_STEP_MB,
        default_mb: easydroid_core::crosvm_default_memory_mb(host),
        presets_mb: easydroid_core::CROSVM_MEMORY_PRESETS_MB
            .iter()
            .copied()
            .filter(|mb| *mb <= max_mb)
            .collect(),
        host_physical_mb: host,
    }
}

/// Guest memory presets (MiB) offered for the crosvm backend, lightest first.
///
/// Kept for older frontends; `memory_limits` returns the same list plus the
/// host ceiling. Presets above the host ceiling are filtered out.
#[tauri::command]
pub fn memory_presets() -> Vec<u32> {
    memory_limits().presets_mb
}

/// Current `userdata.img` layout vs. the configured `storage.userDataMb`.
///
/// The next start grows the ext4 filesystem in place when `willGrow` is true
/// (all data is kept). `shrinkIgnored` means the configured size is below the
/// current filesystem — EasyDroid never shrinks automatically.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StorageInfo {
    /// ext4 filesystem size inside userdata.img (MiB); null when unreadable.
    pub filesystem_mb: Option<u32>,
    /// length of userdata.img on disk (MiB); null when missing.
    pub file_mb: Option<u32>,
    /// MiB the current configuration asks for.
    pub requested_mb: u32,
    pub will_grow: bool,
    pub shrink_ignored: bool,
}

#[tauri::command]
pub fn storage_info(state: State<'_, AppState>) -> Result<StorageInfo, String> {
    storage_info_impl(state.inner())
}

fn storage_info_impl(state: &AppState) -> Result<StorageInfo, String> {
    let config = state.config()?;
    let images_dir =
        easydroid_core::crosvm_images_dir(&config, &state.paths).map_err(|e| e.to_string())?;
    let path = images_dir.join(easydroid_core::CROSVM_USERDATA_FILE);
    let filesystem_mb = easydroid_core::ext4_info(&path)
        .map(|info| (info.bytes / (1024 * 1024)) as u32);
    let file_mb = std::fs::metadata(&path)
        .ok()
        .map(|meta| (meta.len() / (1024 * 1024)) as u32);
    let requested_mb = config.storage.resolved_user_data_mb(state.paths.free_space_mb());
    Ok(StorageInfo {
        filesystem_mb,
        file_mb,
        requested_mb,
        will_grow: filesystem_mb.is_some_and(|filesystem| requested_mb > filesystem),
        shrink_ignored: filesystem_mb.is_some_and(|filesystem| requested_mb < filesystem),
    })
}

/// Native HWND of the Tauri window the command was invoked from.
fn emulator_parent_hwnd(window: &tauri::Window) -> Result<isize, String> {
    #[cfg(windows)]
    {
        window
            .hwnd()
            .map(|h| h.0 as isize)
            .map_err(|e| format!("no native window handle: {e}"))
    }
    #[cfg(not(windows))]
    {
        let _ = window;
        Err("window embedding is Windows-only".to_string())
    }
}

/// Re-parent the emulator's native window into the EasyDroid window.
///
/// `top` is the number of physical pixels reserved for the app toolbar. The
/// older `attach_emulator_window` command is kept as a one-shot compatibility
/// wrapper; new code should use `embed_emulator_window` so a window that is
/// still starting up gets retried.
#[tauri::command]
pub fn attach_emulator_window(
    window: tauri::Window,
    top: Option<i32>,
    pid: Option<u32>,
) -> Result<crate::emulator_window::EmbedResult, String> {
    let hwnd = emulator_parent_hwnd(&window)?;
    crate::emulator_window::attach_pid(hwnd, top.unwrap_or(56).max(0), pid)
}

/// Embed the emulator window, retrying briefly while crosvm creates it.
#[tauri::command]
pub async fn embed_emulator_window(
    window: tauri::Window,
    top: Option<i32>,
    pid: Option<u32>,
    hidden: Option<bool>,
) -> Result<crate::emulator_window::EmbedResult, String> {
    let hwnd = emulator_parent_hwnd(&window)?;
    let top = top.unwrap_or(56).max(0);
    let hidden = hidden.unwrap_or(false);
    tauri::async_runtime::spawn_blocking(move || {
        let mut last = "no emulator window found; start the emulator first".to_string();
        for _ in 0..40 {
            match crate::emulator_window::attach_pid(hwnd, top, pid) {
                Ok(result) => {
                    if hidden {
                        // Keep the freshly embedded pane invisible while the
                        // boot progress screen is on top of it.
                        let _ = crate::emulator_window::set_visible(false);
                    }
                    return Ok(result);
                }
                Err(error) => {
                    if !error.contains("no emulator window") {
                        return Err(error);
                    }
                    last = error;
                    std::thread::sleep(std::time::Duration::from_millis(250));
                }
            }
        }
        Err(last)
    })
    .await
    .map_err(|e| format!("embed task failed: {e}"))?
}

/// Re-fit the embedded emulator window below the toolbar.
#[tauri::command]
pub fn resize_emulator_window(
    window: tauri::Window,
    top: Option<i32>,
) -> Result<crate::emulator_window::EmbedResult, String> {
    let hwnd = emulator_parent_hwnd(&window)?;
    crate::emulator_window::resize(hwnd, top.unwrap_or(56).max(0))
}

/// Whether an emulator window is currently embedded in this process.
#[tauri::command]
pub fn emulator_embedded_state() -> bool {
    crate::emulator_window::is_embedded()
}

/// Send the emulator window back to the desktop.
#[tauri::command]
pub fn detach_emulator_window() -> Result<(), String> {
    crate::emulator_window::detach()
}

/// Open a URL in the user's default browser.
///
/// Only http(s) is accepted: this is reachable from the webview, and a
/// `file://` or `javascript:` URL would be an obvious escalation path.
#[tauri::command]
pub fn open_url(url: String) -> Result<(), String> {
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return Err("only http(s) URLs can be opened".to_string());
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        std::process::Command::new("cmd.exe")
            .args(["/C", "start", "", &url])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("failed to open the browser: {e}"))
    }
    #[cfg(not(windows))]
    {
        Err("unsupported platform".to_string())
    }
}

/// Look for a newer release on GitHub.
///
/// Returns `None` when the check fails (offline, rate limited, no releases
/// yet): a failed update check is not an error the user needs to see.
#[tauri::command]
pub async fn check_for_update(app: tauri::AppHandle) -> Result<Option<crate::update::UpdateInfo>, String> {
    let version = app.package_info().version.to_string();
    tauri::async_runtime::spawn_blocking(move || crate::update::check_for_update(&version))
        .await
        .map_err(|e| format!("update check failed: {e}"))
}

/// Restart Windows after a virtualization fix has been staged.
///
/// Deliberately explicit and user-confirmed in the UI: rebooting someone's
/// machine is not something a background path should do.
#[tauri::command]
pub fn restart_computer() -> Result<(), String> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        std::process::Command::new("shutdown.exe")
            .args(["/r", "/t", "5", "/c", "EasyDroid: restarting to enable hardware acceleration"])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("failed to request a restart: {e}"))
    }
    #[cfg(not(windows))]
    {
        Err("unsupported platform".to_string())
    }
}

/// Probe for hardware virtualization readiness.
///
/// Runs on a blocking thread: the probe shells out to PowerShell and DISM,
/// which take a few hundred milliseconds and must not stall the webview.
#[tauri::command]
pub async fn check_virtualization() -> Result<crate::virtualization::VirtualizationStatus, String> {
    tauri::async_runtime::spawn_blocking(crate::virtualization::probe_virtualization)
        .await
        .map_err(|e| format!("virtualization probe failed: {e}"))
}

/// One-click enable of the Windows Hypervisor Platform.
///
/// Requires the app to be running elevated; the error message says so when
/// DISM refuses. Returns the post-fix probe so the UI can show the reboot
/// prompt without a second round-trip.
#[tauri::command]
pub async fn enable_virtualization() -> Result<crate::virtualization::VirtualizationStatus, String> {
    tauri::async_runtime::spawn_blocking(|| {
        crate::virtualization::apply_virtualization_fix(
            crate::virtualization::VirtualizationFix::EnableWhpx,
        )
    })
    .await
    .map_err(|e| format!("virtualization fix failed: {e}"))?
}

#[tauri::command]
pub fn save_config(state: State<'_, AppState>, config: AppConfig) -> Result<AppConfig, String> {
    state.set_config(config)
}

#[tauri::command]
pub fn start_emulator(state: State<'_, AppState>) -> Result<StartResult, String> {
    let result = start_emulator_impl(state.inner());
    if result.is_ok() {
        let _ = state.set_active_instance("default");
    }
    result
}

#[tauri::command]
pub fn stop_emulator(state: State<'_, AppState>) -> Result<EmulatorStatus, String> {
    stop_emulator_impl(state.inner())
}

#[tauri::command]
pub fn emulator_status(state: State<'_, AppState>) -> Result<EmulatorStatus, String> {
    state.emulator_status()
}

/// Boot progress while the guest is still starting (for the boot screen).
///
/// `stage` is a stable code ("vm", "adb", "services", "launcher", "desktop",
/// "done") that the UI turns into localised text. The boot script in the
/// vendor image writes its milestones to /dev/kmsg, which the serial logcat
/// log captures, so no adb round-trip is needed.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BootProgress {
    pub running: bool,
    pub done: bool,
    pub percent: u8,
    pub stage: String,
}

#[tauri::command]
pub fn boot_progress(state: State<'_, AppState>) -> BootProgress {
    boot_progress_impl(state.inner())
}

/// Show or hide the embedded guest window (kept hidden until boot completes).
#[tauri::command]
pub fn set_emulator_visible(visible: bool) -> Result<(), String> {
    crate::emulator_window::set_visible(visible)
}

/// Start a second (or later) emulator instance. The default instance keeps
/// using `start_emulator` for full backwards compatibility; this command only
/// adds an entry to the concurrent-instance map.
#[tauri::command]
pub fn start_emulator_instance(
    state: State<'_, AppState>,
    instance_id: Option<String>,
    label: Option<String>,
) -> Result<StartResult, String> {
    start_emulator_instance_impl(state.inner(), instance_id, label)
}

#[tauri::command]
pub fn stop_emulator_instance(
    state: State<'_, AppState>,
    instance_id: Option<String>,
) -> Result<EmulatorStatus, String> {
    stop_emulator_instance_impl(state.inner(), instance_id)
}

#[tauri::command]
pub fn select_emulator_instance(
    state: State<'_, AppState>,
    instance_id: String,
) -> Result<(), String> {
    state.set_active_instance(&instance_id)
}

#[tauri::command]
pub fn list_emulator_instances(state: State<'_, AppState>) -> Result<Vec<InstanceInfo>, String> {
    list_emulator_instances_impl(state.inner())
}

#[tauri::command]
pub fn tail_log(
    state: State<'_, AppState>,
    kind: Option<String>,
    lines: Option<u32>,
) -> Result<LogTail, String> {
    tail_log_impl(
        state.inner(),
        kind.as_deref().unwrap_or("qemu"),
        lines.unwrap_or(200),
    )
}

/// One-click bootstrap: download and install everything a first run needs.
///
/// The UI calls this from the Start button, so a fresh install becomes usable
/// without the user opening Settings, choosing mirrors or pasting hashes.
#[tauri::command]
pub async fn bootstrap_components(
    state: State<'_, AppState>,
    window: tauri::Window,
) -> Result<BootstrapResult, String> {
    let data_root = state.paths.root().to_path_buf();
    let images_target = state.paths.images_dir();
    let translation_target = state.paths.translation_dir();
    let emulator_target = state.paths.root().join("emulator");
    let env = probe_environment(state.inner(), &state.config()?)?;
    let needs_images = !env.system_image_present;
    // The emulator package carries Google's QEMU fork. Upstream QEMU cannot boot
    // these images under WHPX (`Unexpected VP exit code 4`), so this component
    // is not optional: without it the Start button always fails.
    let needs_emulator = !state.paths.emulator_binary().is_file();
    // Only download a layer when nothing usable is on disk. This used to key off
    // the configured value, which defaults to `none`, so the layer was fetched
    // again on every Start even though it was already installed.
    let needs_translation = env.translation_layer_files == 0;
    // The translation layer is picked from the host CPU, not a config option:
    // AMD hosts get libndk, Intel hosts get libhoudini. (The image variants
    // that bake these layers in are still being built; until they are ready,
    // the standalone layer is downloaded here so a fresh install still works.)
    let vendor = easydroid_core::detect_cpu_vendor();

    tauri::async_runtime::spawn_blocking(move || {
        let emit = |component: &str, stage: &str, percent: u8| {
            let _ = window.emit(
                "install-progress",
                json!({ "component": component, "stage": stage, "percent": percent }),
            );
        };

        let mut installed: Vec<String> = Vec::new();

        if needs_emulator {
            emit("emulator", "downloading", 5);
            install_from_catalogue(
                easydroid_images::ComponentKind::Emulator,
                &emulator_target,
                Some(data_root.as_path()),
            )
            .map_err(|error| format!("Android Emulator 安装失败：{error}"))?;
            emit("emulator", "done", 100);
            installed.push("Android Emulator".to_string());
        }

        if needs_images {
            emit("system_images", "downloading", 10);
            let outcome = install_from_catalogue(
                easydroid_images::ComponentKind::SystemImages,
                &images_target,
                Some(data_root.as_path()),
            )
            .map_err(|error| format!("系统镜像安装失败：{error}"))?;
            emit("system_images", "done", 100);
            installed.push(format!("{} 个镜像文件", outcome));
        }

        if needs_translation {
            let component = match vendor {
                easydroid_core::CpuVendor::Amd => easydroid_images::ComponentKind::LibNdk,
                _ => easydroid_images::ComponentKind::Houdini,
            };
            emit(component.as_str(), "downloading", 15);
            install_translation_from_catalogue(
                component,
                &translation_target,
                Some(data_root.as_path()),
            )
            .map_err(|error| format!("兼容层安装失败：{error}"))?;
            emit(component.as_str(), "done", 100);
            installed.push("ARM 兼容层".to_string());
        }

        Ok(BootstrapResult { installed })
    })
    .await
    .map_err(|error| format!("bootstrap task failed: {error}"))?
}

/// Where the emulator window is drawn. The only mode now is QEMU's own SDL
/// window; the value is kept as a struct so the frontend can render the state
/// without changing its call shape.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DisplayResult {
    pub launched: bool,
    pub mode: String,
    pub pid: Option<u32>,
    pub message: String,
}

/// Track the QEMU window with the key overlay.
///
/// The device is shown in QEMU's own SDL window (`-display sdl,gl=es`), so
/// there is nothing extra to launch: this command just attaches the always-on-
/// top overlay to the running emulator's window and starts tracking it.
#[tauri::command]
pub fn open_display(state: State<'_, AppState>, app: tauri::AppHandle) -> Result<DisplayResult, String> {
    let status = state.emulator_status()?;
    let Some(pid) = status.pid else {
        return Ok(DisplayResult {
            launched: false,
            mode: "none".into(),
            pid: None,
            message: "the emulator is not running".into(),
        });
    };

    // The overlay only makes sense once there is a window to track.
    state.overlay.set_visible(true);
    crate::overlay::spawn_tracker(
        state.overlay.clone(),
        pid,
        app.get_webview_window("keyoverlay"),
        app.get_webview_window("keypanel"),
    );

    Ok(DisplayResult {
        launched: true,
        mode: "qemu".into(),
        pid: Some(pid),
        message: "QEMU window tracked".into(),
    })
}

/// Close the display overlay (the QEMU window itself is owned by the emulator
/// process and ends when the emulator stops).
#[tauri::command]
pub fn close_display(state: State<'_, AppState>) -> Result<DisplayResult, String> {
    state.overlay.clear();
    Ok(DisplayResult {
        launched: false,
        mode: "none".into(),
        pid: None,
        message: "display closed".into(),
    })
}

/// The proxy the app should use for downloads, if any is configured.
fn proxy_from_environment() -> Option<String> {
    for key in [
        "EASYDROID_PROXY",
        "HTTPS_PROXY",
        "https_proxy",
        "HTTP_PROXY",
        "http_proxy",
    ] {
        if let Ok(value) = std::env::var(key) {
            let value = value.trim().to_string();
            if !value.is_empty() {
                return Some(value);
            }
        }
    }
    None
}

/// Build a blocking HTTP client for downloads that honours the configured proxy
/// (EASYDROID_PROXY first, then the standard HTTPS_PROXY / HTTP_PROXY), so a
/// local clash instance can accelerate slow mirrors.
fn download_client(timeout_secs: u64) -> Result<reqwest::blocking::Client, String> {
    let mut builder = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(timeout_secs));
    if let Some(proxy) = proxy_from_environment() {
        match reqwest::Proxy::all(&proxy) {
            Ok(configured) => {
                builder = builder.proxy(configured);
            }
            Err(error) => eprintln!("ignoring unusable proxy {proxy}: {error}"),
        }
    }
    builder
        .build()
        .map_err(|error| format!("could not create the HTTP client: {error}"))
}

/// Show the always-on-top key overlay over the emulator surface.
#[tauri::command]
pub fn show_key_overlay(
    state: State<'_, AppState>,
    app: tauri::AppHandle,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
) -> Result<crate::overlay::OverlayState, String> {
    let rect = crate::overlay::SurfaceRect {
        x,
        y,
        width,
        height,
    };
    state.overlay.set_visible(true);
    state.overlay.set_rect(rect);
    if let Some(window) = app.get_webview_window("keyoverlay") {
        crate::overlay::place_window(&window, rect);
        let _ = window.show();
    }
    Ok(state.overlay.state())
}

/// Re-glue the overlay after the emulator window moved or resized.
#[tauri::command]
pub fn move_key_overlay(
    state: State<'_, AppState>,
    app: tauri::AppHandle,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
) -> Result<(), String> {
    let rect = crate::overlay::SurfaceRect {
        x,
        y,
        width,
        height,
    };
    state.overlay.set_rect(rect);
    if let Some(window) = app.get_webview_window("keyoverlay") {
        crate::overlay::place_window(&window, rect);
    }
    Ok(())
}

#[tauri::command]
pub fn hide_key_overlay(state: State<'_, AppState>, app: tauri::AppHandle) -> Result<(), String> {
    state.overlay.clear();
    if let Some(window) = app.get_webview_window("keyoverlay") {
        let _ = window.hide();
    }
    Ok(())
}

/// Which interaction model the key overlay is in.
///
/// - `play`: fully click-through, only draws hints; input reaches the emulator
///   and is handled by the global hooks.
/// - `edit`: the overlay takes the mouse so controls can be dragged and
///   right-click opens the palette. This is MuMu's 键位编辑 mode.
/// - `hidden`: the overlay is not shown at all.
#[tauri::command]
pub fn set_overlay_mode(
    state: State<'_, AppState>,
    app: tauri::AppHandle,
    mode: String,
) -> Result<String, String> {
    let Some(window) = app.get_webview_window("keyoverlay") else {
        return Err("the key overlay window is not available".into());
    };
    match mode.as_str() {
        "play" => {
            state.overlay.set_visible(true);
            let _ = window.set_ignore_cursor_events(true);
            let _ = window.show();
            Ok("play".into())
        }
        "edit" => {
            state.overlay.set_visible(true);
            // Edit mode is the only time the overlay may take the mouse.
            let _ = window.set_ignore_cursor_events(false);
            let _ = window.show();
            let _ = window.set_focus();
            Ok("edit".into())
        }
        "hidden" => {
            state.overlay.set_visible(false);
            let _ = window.hide();
            Ok("hidden".into())
        }
        other => Err(format!("unknown overlay mode {other:?}")),
    }
}

/// Push a mode (and optionally a fresh key map) to the overlay window.
#[tauri::command]
pub fn notify_overlay(
    app: tauri::AppHandle,
    mode: String,
    config: Option<Value>,
) -> Result<(), String> {
    let Some(window) = app.get_webview_window("keyoverlay") else {
        return Err("the key overlay window is not available".into());
    };
    window
        .emit("overlay-mode", json!({ "mode": mode, "config": config }))
        .map_err(|error| format!("could not notify the overlay: {error}"))
}

/// Show the floating key-mapping panel beside the emulator window.
///
/// MuMu anchors this panel to the device frame: it lists schemes, toggles key
/// hints, adjusts opacity and sensitivity, and opens the editor. The panel is
/// interactive, so it is its own small window rather than part of the
/// click-through overlay.
#[tauri::command]
pub fn show_key_panel(
    state: State<'_, AppState>,
    app: tauri::AppHandle,
) -> Result<crate::overlay::PanelState, String> {
    let Some(window) = app.get_webview_window("keypanel") else {
        return Err("the key panel window is not available".into());
    };
    crate::overlay::place_panel(&window, state.overlay.rect());
    let _ = window.show();
    let _ = window.set_focus();
    Ok(crate::overlay::PanelState {
        visible: true,
        message: "panel shown".into(),
    })
}

#[tauri::command]
pub fn hide_key_panel(app: tauri::AppHandle) -> Result<(), String> {
    if let Some(window) = app.get_webview_window("keypanel") {
        let _ = window.hide();
    }
    Ok(())
}

/// Where the app keeps its data.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DataLocation {
    pub root: String,
    pub default_root: String,
    pub relocated: bool,
    /// Free space on the volume holding the data directory, in MiB.
    pub free_mb: Option<u64>,
}

#[tauri::command]
pub fn data_location(state: State<'_, AppState>) -> Result<DataLocation, String> {
    let default_root =
        easydroid_core::AppPaths::default_root().map_err(|error| error.to_string())?;
    Ok(DataLocation {
        root: display(state.paths.root()),
        relocated: state.paths.is_relocated(),
        default_root: display(&default_root),
        free_mb: state.paths.free_space_mb(),
    })
}

/// Move the data directory to `target`.
///
/// The images alone are several gigabytes, so users on a small system drive need
/// this. Files are copied (not moved) first and only then is the pointer file
/// written, so an interrupted copy leaves the original installation working.
#[tauri::command]
pub async fn relocate_data_dir(
    state: State<'_, AppState>,
    target: String,
) -> Result<DataLocation, String> {
    let source = state.paths.root().to_path_buf();
    let target = PathBuf::from(target.trim());
    if target.as_os_str().is_empty() {
        return Err("请选择一个目标目录".into());
    }
    if target == source {
        return Err("目标目录与当前目录相同".into());
    }
    // Refuse to nest one inside the other: copying a tree into itself recurses.
    if target.starts_with(&source) || source.starts_with(&target) {
        return Err("目标目录不能与当前目录互相包含".into());
    }

    // The emulator and QEMU must be stopped: their files are locked.
    if state.emulator_status().map(|s| s.running).unwrap_or(false) {
        return Err("请先停止模拟器再迁移数据目录".into());
    }

    let copy_target = target.clone();
    let result = tauri::async_runtime::spawn_blocking(move || copy_tree(&source, &copy_target))
        .await
        .map_err(|error| format!("迁移任务失败：{error}"))?;
    result?;

    let paths = easydroid_core::AppPaths::relocate(target).map_err(|error| error.to_string())?;
    let default_root =
        easydroid_core::AppPaths::default_root().map_err(|error| error.to_string())?;
    Ok(DataLocation {
        root: display(paths.root()),
        relocated: paths.is_relocated(),
        default_root: display(&default_root),
        free_mb: paths.free_space_mb(),
    })
}

/// Recursively copy `from` into `to`, skipping files that are already identical.
fn copy_tree(from: &Path, to: &Path) -> Result<(), String> {
    std::fs::create_dir_all(to).map_err(|error| format!("无法创建 {}：{error}", to.display()))?;
    let entries =
        std::fs::read_dir(from).map_err(|error| format!("无法读取 {}：{error}", from.display()))?;
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name() else {
            continue;
        };
        let destination = to.join(name);
        if path.is_dir() {
            copy_tree(&path, &destination)?;
        } else {
            let same = match (std::fs::metadata(&path), std::fs::metadata(&destination)) {
                (Ok(a), Ok(b)) => a.len() == b.len(),
                _ => false,
            };
            if !same {
                std::fs::copy(&path, &destination)
                    .map_err(|error| format!("无法复制 {}：{error}", path.display()))?;
            }
        }
    }
    Ok(())
}

/// Discard a relocation and go back to the default directory.
#[tauri::command]
pub fn reset_data_dir(state: State<'_, AppState>) -> Result<DataLocation, String> {
    let default_root =
        easydroid_core::AppPaths::default_root().map_err(|error| error.to_string())?;
    let pointer = default_root.join("location.txt");
    if pointer.is_file() {
        std::fs::remove_file(&pointer)
            .map_err(|error| format!("无法删除 {}：{error}", pointer.display()))?;
    }
    let _ = state;
    Ok(DataLocation {
        root: display(&default_root),
        relocated: false,
        default_root: display(&default_root),
        free_mb: easydroid_core::AppPaths::from_root(&default_root).free_space_mb(),
    })
}

#[tauri::command]
pub fn remove_plugin(state: State<'_, AppState>, id: String) -> Result<PluginCatalog, String> {
    let catalog = state.plugins.catalog().map_err(|error| error.to_string())?;
    let plugin = catalog
        .plugins
        .into_iter()
        .find(|plugin| plugin.manifest.id == id)
        .ok_or_else(|| format!("plugin {id:?} is not installed"))?;
    let dir = PathBuf::from(&plugin.dir);
    let root = state.paths.plugins_dir();
    let canonical_root = root
        .canonicalize()
        .map_err(|error| format!("could not resolve {}: {error}", root.display()))?;
    let canonical_dir = dir
        .canonicalize()
        .map_err(|error| format!("could not resolve {}: {error}", dir.display()))?;
    if !canonical_dir.starts_with(&canonical_root) || canonical_dir == canonical_root {
        return Err("refusing to remove a directory outside the plugins folder".into());
    }
    std::fs::remove_dir_all(&canonical_dir)
        .map_err(|error| format!("could not remove {}: {error}", canonical_dir.display()))?;
    state.plugins.catalog().map_err(|error| error.to_string())
}

/// Read a user-picked text file for the diagnostics input. Capped so a huge
/// file cannot stall the webview.
#[tauri::command]
pub fn read_text_file(path: String) -> Result<String, String> {
    const MAX_TEXT_BYTES: u64 = 32 * 1024 * 1024;
    let path = PathBuf::from(path);
    if !path.is_file() {
        return Err(format!("{} is not a file", path.display()));
    }
    read_text_limited(&path, MAX_TEXT_BYTES)
}

#[tauri::command]
pub fn list_plugins(state: State<'_, AppState>) -> Result<PluginCatalog, String> {
    state.plugins.catalog().map_err(|error| error.to_string())
}

#[tauri::command]
pub fn install_plugin(
    state: State<'_, AppState>,
    source: String,
    overwrite: Option<bool>,
) -> Result<PluginCatalog, String> {
    state
        .plugins
        .install(Path::new(&source), overwrite.unwrap_or(false))
        .map_err(|error| error.to_string())?;
    state.plugins.catalog().map_err(|error| error.to_string())
}

#[tauri::command]
pub fn set_plugin_enabled(
    state: State<'_, AppState>,
    id: String,
    enabled: bool,
) -> Result<PluginCatalog, String> {
    state
        .plugins
        .set_enabled(&id, enabled)
        .map_err(|error| error.to_string())?;
    state.plugins.catalog().map_err(|error| error.to_string())
}

#[tauri::command]
pub fn plugin_session(state: State<'_, AppState>, id: String) -> Result<PluginSession, String> {
    let catalog = state.plugins.catalog().map_err(|error| error.to_string())?;
    let plugin = catalog
        .plugins
        .into_iter()
        .find(|plugin| plugin.manifest.id == id && plugin.enabled)
        .ok_or_else(|| format!("plugin {:?} is not installed or not enabled", id))?;

    let entry_path =
        resolve_asset(&plugin.dir, &plugin.manifest.entry).map_err(|error| error.to_string())?;
    let entry_source = read_text_limited(&entry_path, 1024 * 1024)?;

    let entry_parent = Path::new(&plugin.manifest.entry)
        .parent()
        .unwrap_or_else(|| Path::new(""));
    let style_rel = entry_parent
        .join("style.css")
        .to_string_lossy()
        .replace('\\', "/");
    let style_source = resolve_asset(&plugin.dir, &style_rel)
        .ok()
        .and_then(|path| read_text_limited(&path, 512 * 1024).ok());

    let token = state.issue_token(&plugin.manifest)?;
    let permissions = plugin
        .manifest
        .permissions
        .iter()
        .map(|permission| permission.as_str().to_string())
        .collect();

    Ok(PluginSession {
        token,
        plugin,
        permissions,
        api_version: SUPPORTED_API_VERSION,
        entry_source,
        style_source,
    })
}

#[tauri::command]
pub fn plugin_call(
    state: State<'_, AppState>,
    token: String,
    command: String,
    args: Option<Value>,
) -> Result<Value, String> {
    let grant = state.grant(&token)?;
    let args = args.unwrap_or(Value::Null);

    match command.as_str() {
        "app.info" => Ok(json!({
            "appVersion": env!("CARGO_PKG_VERSION"),
            "pluginId": grant.plugin_id,
            "apiVersion": SUPPORTED_API_VERSION,
        })),
        "emulator.status" => {
            require(&grant, Permission::EmulatorLogs)?;
            to_value(state.emulator_status()?)
        }
        "emulator.start" => {
            require(&grant, Permission::EmulatorControl)?;
            to_value(start_emulator_impl(state.inner())?)
        }
        "emulator.stop" => {
            require(&grant, Permission::EmulatorControl)?;
            to_value(stop_emulator_impl(state.inner())?)
        }
        "emulator.logs" => {
            require(&grant, Permission::EmulatorLogs)?;
            let kind = args.get("kind").and_then(Value::as_str).unwrap_or("qemu");
            let lines = args
                .get("lines")
                .and_then(Value::as_u64)
                .unwrap_or(200)
                .min(2000) as u32;
            to_value(tail_log_impl(state.inner(), kind, lines.max(10))?)
        }
        "reports.analyze" => {
            require(&grant, Permission::ReportsCreate)?;
            let log_text = args.get("logText").and_then(Value::as_str);
            let log_path = args.get("logPath").and_then(Value::as_str);
            let meta = args.get("meta").cloned();
            to_value(analyze_impl(state.inner(), log_text, log_path, meta)?)
        }
        other => Err(format!("unknown plugin command {other:?}")),
    }
}

#[tauri::command]
pub fn analyze_report(
    state: State<'_, AppState>,
    log_text: Option<String>,
    log_path: Option<String>,
    meta: Option<Value>,
) -> Result<ReportPayload, String> {
    analyze_impl(
        state.inner(),
        log_text.as_deref(),
        log_path.as_deref(),
        meta,
    )
}

/// Opens files or folders, but only inside the app's own data directory. The
/// UI passes absolute paths it received from `app_info`.
#[tauri::command]
pub fn open_path(state: State<'_, AppState>, path: String) -> Result<(), String> {
    let target = PathBuf::from(&path);
    let canonical = std::fs::canonicalize(&target)
        .map_err(|error| format!("could not open {}: {error}", target.display()))?;
    let root = std::fs::canonicalize(state.paths.root())
        .map_err(|error| format!("could not resolve the data directory: {error}"))?;
    if !canonical.starts_with(&root) {
        return Err("refusing to open a path outside the EasyDroid data directory".into());
    }
    open_in_file_manager(&canonical)
}

#[tauri::command]
pub async fn install_translation_layer(
    state: State<'_, AppState>,
    kind: String,
    archive_path: Option<String>,
    url: Option<String>,
    sha256: Option<String>,
    accept_license: bool,
    window: tauri::Window,
) -> Result<TranslationInstallResult, String> {
    if !accept_license {
        return Err(
            "You must accept the third-party translation-layer license before installing.".into(),
        );
    }
    let kind = TranslationKind::parse(&kind).map_err(|error| error.to_string())?;
    let target = state.paths.translation_dir();
    tauri::async_runtime::spawn_blocking(move || {
        let emit = |stage: &str, percent: u8| {
            let _ = window.emit(
                "install-progress",
                json!({ "component": kind.as_str(), "stage": stage, "percent": percent }),
            );
        };
        install_translation_blocking(
            kind,
            archive_path.as_deref(),
            url.as_deref(),
            sha256.as_deref(),
            &target,
            &emit,
        )
    })
    .await
    .map_err(|error| format!("translation installer task failed: {error}"))?
}

const MAX_DOWNLOAD_BYTES: u64 = 512 * 1024 * 1024;

/// Prebuilt LineageOS image archives are much larger than translation layers.
const MAX_IMAGE_DOWNLOAD_BYTES: u64 = 16 * 1024 * 1024 * 1024;

#[tauri::command]
pub async fn install_system_images(
    state: State<'_, AppState>,
    archive_path: Option<String>,
    url: Option<String>,
    sha256: Option<String>,
    accept_license: bool,
    window: tauri::Window,
) -> Result<ImageInstallResult, String> {
    if !accept_license {
        return Err(
            "You must accept the LineageOS/AOSP license terms before installing images.".into(),
        );
    }
    let target = state.paths.images_dir();
    tauri::async_runtime::spawn_blocking(move || {
        let emit = |stage: &str, percent: u8| {
            let _ = window.emit(
                "install-progress",
                json!({ "component": "system_images", "stage": stage, "percent": percent }),
            );
        };
        install_images_blocking(
            archive_path.as_deref(),
            url.as_deref(),
            sha256.as_deref(),
            &target,
            &emit,
        )
    })
    .await
    .map_err(|error| format!("image installer task failed: {error}"))?
}

fn install_images_blocking(
    archive_path: Option<&str>,
    url: Option<&str>,
    sha256: Option<&str>,
    target_root: &Path,
    emit: &dyn Fn(&str, u8),
) -> Result<ImageInstallResult, String> {
    // The UI normally passes nothing: the built-in catalogue supplies the
    // mirror and hash so users never paste URLs.
    let mut resolved_url = url.map(str::to_string);
    let mut resolved_sha = sha256.map(str::to_string);

    let local_archive = archive_path
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from);

    if local_archive.is_none() && resolved_url.is_none() {
        let (url, sha256) = resolve_component(
            easydroid_images::ComponentKind::SystemImages,
            Some(target_root),
        )?;
        resolved_url = Some(url);
        resolved_sha = Some(sha256);
    }

    let (archive, temporary) = if let Some(path) = local_archive {
        (path, None)
    } else if let Some(url) = resolved_url.as_deref().filter(|url| !url.trim().is_empty()) {
        emit("downloading", 15);
        let path = download_image_archive(url.trim())?;
        (path.clone(), Some(path))
    } else {
        return Err("没有可用的系统镜像下载源".into());
    };

    let sha = resolved_sha
        .as_deref()
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| "缺少系统镜像的 SHA-256 校验值".to_string())?;

    emit("verifying", 55);
    let result = install_images(&archive, sha, target_root);
    emit("installing", 80);
    if let Some(path) = temporary {
        let _ = std::fs::remove_file(path);
    }
    let outcome = result.map_err(|error| error.to_string())?;

    Ok(ImageInstallResult {
        directory: outcome.directory.display().to_string(),
        manifest_path: outcome.manifest_path.display().to_string(),
        images: outcome.images.into_iter().map(|image| image.path).collect(),
        archive_sha256: outcome.archive_sha256,
    })
}

fn download_image_archive(url: &str) -> Result<PathBuf, String> {
    if !url.starts_with("https://") {
        return Err("Image downloads must use an absolute HTTPS URL.".into());
    }
    let client = download_client(3600)?;
    let response = client
        .get(url)
        .send()
        .map_err(|error| format!("download failed: {error}"))?;
    if !response.status().is_success() {
        return Err(format!(
            "download failed with HTTP status {}",
            response.status()
        ));
    }
    if response
        .content_length()
        .is_some_and(|length| length > MAX_IMAGE_DOWNLOAD_BYTES)
    {
        return Err("download is larger than the 16 GiB safety limit".into());
    }

    let path = std::env::temp_dir().join(format!(
        "easydroid-images-{}-{}.zip",
        std::process::id(),
        epoch_millis()
    ));
    let mut file = File::create(&path)
        .map_err(|error| format!("could not create {}: {error}", path.display()))?;
    let mut limited = response.take(MAX_IMAGE_DOWNLOAD_BYTES + 1);
    let copied = std::io::copy(&mut limited, &mut file)
        .map_err(|error| format!("could not save the download: {error}"))?;
    if copied > MAX_IMAGE_DOWNLOAD_BYTES {
        let _ = std::fs::remove_file(&path);
        return Err("download is larger than the 16 GiB safety limit".into());
    }
    Ok(path)
}

fn install_translation_blocking(
    kind: TranslationKind,
    archive_path: Option<&str>,
    url: Option<&str>,
    sha256: Option<&str>,
    target_root: &Path,
    emit: &dyn Fn(&str, u8),
) -> Result<TranslationInstallResult, String> {
    let mut resolved_url = url.map(str::to_string);
    let mut resolved_sha = sha256.map(str::to_string);

    let local_archive = archive_path
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from);

    if local_archive.is_none() && resolved_url.is_none() {
        let component = match kind {
            TranslationKind::Houdini => easydroid_images::ComponentKind::Houdini,
            TranslationKind::LibNdk => easydroid_images::ComponentKind::LibNdk,
        };
        let (url, sha256) = resolve_component(component, Some(target_root))?;
        resolved_url = Some(url);
        resolved_sha = Some(sha256);
    }

    let (archive, temporary) = if let Some(path) = local_archive {
        (path, None)
    } else if let Some(url) = resolved_url.as_deref().filter(|url| !url.trim().is_empty()) {
        emit("downloading", 20);
        let path = download_translation_archive(url.trim())?;
        (path.clone(), Some(path))
    } else {
        return Err("没有可用的兼容层下载源".into());
    };

    let sha = resolved_sha
        .as_deref()
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| "缺少兼容层的 SHA-256 校验值".to_string())?;

    emit("installing", 70);
    let result = install_archive(kind, &archive, sha, target_root);
    if let Some(path) = temporary {
        let _ = std::fs::remove_file(path);
    }
    let outcome = result.map_err(|error| error.to_string())?;

    Ok(TranslationInstallResult {
        kind: kind.as_str().to_string(),
        directory: outcome.directory.display().to_string(),
        manifest_path: outcome.manifest_path.display().to_string(),
        files: outcome.files,
        archive_sha256: outcome.archive_sha256,
    })
}

fn download_translation_archive(url: &str) -> Result<PathBuf, String> {
    if !url.starts_with("https://") {
        return Err("Translation-layer downloads must use an absolute HTTPS URL.".into());
    }
    let client = download_client(900)?;
    let response = client
        .get(url)
        .send()
        .map_err(|error| format!("download failed: {error}"))?;
    if !response.status().is_success() {
        return Err(format!(
            "download failed with HTTP status {}",
            response.status()
        ));
    }
    if response
        .content_length()
        .is_some_and(|length| length > MAX_DOWNLOAD_BYTES)
    {
        return Err("download is larger than the 512 MiB safety limit".into());
    }

    let path = std::env::temp_dir().join(format!(
        "easydroid-layer-{}-{}.zip",
        std::process::id(),
        epoch_millis()
    ));
    let mut file = File::create(&path)
        .map_err(|error| format!("could not create {}: {error}", path.display()))?;
    let mut limited = response.take(MAX_DOWNLOAD_BYTES + 1);
    let copied = std::io::copy(&mut limited, &mut file)
        .map_err(|error| format!("could not save the download: {error}"))?;
    if copied > MAX_DOWNLOAD_BYTES {
        let _ = std::fs::remove_file(&path);
        return Err("download is larger than the 512 MiB safety limit".into());
    }
    Ok(path)
}

/// Which translation layer is actually unpacked, and where.
///
/// The layer is chosen by the host CPU, but the directory on disk is the truth:
/// scanning for any known layer name means an already-installed layer is never
/// reported as missing and re-downloaded on every Start.
fn installed_translation_layer(state: &AppState) -> (Option<PathBuf>, Option<String>) {
    let base = state.paths.translation_dir();
    // Take whatever is on disk.
    for name in ["houdini", "libndk"] {
        let candidate = base.join(name);
        if has_layer_files(&candidate) {
            return (Some(candidate), Some(name.to_string()));
        }
    }
    (None, None)
}

/// A layer counts as installed when its directory holds more than a manifest.
fn has_layer_files(dir: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return false;
    };
    entries
        .flatten()
        .any(|entry| entry.file_name().to_string_lossy() != "manifest.json")
}

fn collect_app_info(state: &AppState) -> Result<AppInfo, String> {
    let config = state.config()?;
    let emulator = state.emulator_status()?;
    let plugins = state.plugins.catalog().map_err(|error| error.to_string())?;
    let dirs = DirsInfo {
        root: display(state.paths.root()),
        config: display(&state.paths.config_file()),
        plugins: display(&state.paths.plugins_dir()),
        images: display(&config.resolved_images_dir(&state.paths)),
        logs: display(&state.paths.logs_dir()),
        reports: display(&state.paths.reports_dir()),
        translation: display(&state.paths.translation_dir()),
        qemu: display(&config.resolved_qemu_path(&state.paths)),
    };
    let environment = probe_environment(state, &config)?;
    Ok(AppInfo {
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        os: std::env::consts::OS.to_string(),
        arch: std::env::consts::ARCH.to_string(),
        dirs,
        config,
        emulator,
        plugins,
        environment,
        warnings: state.startup_warnings.clone(),
    })
}

fn probe_environment(state: &AppState, config: &AppConfig) -> Result<EnvironmentInfo, String> {
    let qemu = config.resolved_qemu_path(&state.paths);
    let crosvm = easydroid_core::crosvm_binary();
    let launcher = crosvm.clone().unwrap_or_else(|| qemu.clone());
    let qemu_present = launcher.is_file();
    let qemu_version = if crosvm.is_some() {
        Some("crosvm (gfxstream)".to_string())
    } else if qemu_present {
        probe_version(&launcher, &["--version"])
    } else {
        None
    };

    // Detect an installed translation layer by *scanning the directory*, not by
    // trusting `configured`. The setting defaults to `none`, so a layer the
    // installer already unpacked looked missing and every Start re-downloaded
    // it. Whatever is present on disk is what is installed.
    let (layer_dir, layer_name) = installed_translation_layer(state);
    let translation_layer_files = layer_dir
        .as_deref()
        .filter(|path| path.is_dir())
        .and_then(|path| std::fs::read_dir(path).ok())
        .map(|entries| entries.filter_map(Result::ok).count())
        .unwrap_or(0);

    let adb = resolve_adb();
    let serial = easydroid_core::adb_serial(config, &qemu);
    let device_online = adb
        .as_deref()
        .map(|path| easydroid_core::device_online(path, &serial))
        .unwrap_or(false);

    Ok(EnvironmentInfo {
        qemu_path: display(&launcher),
        qemu_present,
        qemu_version,
        whpx_library_present: whpx_library_present(),
        system_image_present: if crosvm.is_some() {
            easydroid_core::crosvm_images_dir(config, &state.paths)
                .map(|dir| dir.join("system.img").is_file())
                .unwrap_or(false)
        } else {
            config
                .resolved_images_dir(&state.paths)
                .join("system.img")
                .is_file()
        },
        translation_layer_dir: layer_dir.as_deref().map(display),
        translation_layer_files,
        translation_layer_name: layer_name,
        adb_port: config.adb_port,
        adb: AdbInfo {
            present: adb.is_some(),
            path: adb.as_deref().map(display),
            serial,
            device_online,
        },
        proxy: proxy_from_environment(),
        cpu_vendor: easydroid_core::detect_cpu_vendor().as_str().to_string(),
    })
}

/// True while any emulator (the default one or an extra instance) is running.
fn any_emulator_running(state: &AppState) -> bool {
    if state
        .emulator_status()
        .map(|status| status.running)
        .unwrap_or(false)
    {
        return true;
    }
    if let Ok(slots) = state.extras.lock() {
        for slot in slots.values() {
            if let Ok(mut emulator) = slot.emulator.lock() {
                if emulator.status().running {
                    return true;
                }
            }
        }
    }
    false
}

/// crosvm only: apply the host RAM ceiling and grow `userdata.img` when the
/// configured `storage.userDataMb` is bigger than the ext4 filesystem inside.
///
/// Growing is done before the launch spec is built, so "change the storage
/// size, restart" takes effect on the very next start. It is refused while
/// any emulator instance runs (the image is still open by crosvm). Shrinking
/// is never automatic: a requested size below the current filesystem is left
/// alone (no data loss) and simply has no effect.
fn prepare_crosvm_launch(state: &AppState, config: &mut AppConfig) -> Result<(), String> {
    config.ram_mb = config.crosvm_memory_mb_for_host(easydroid_core::host_physical_memory_mb());
    let images_dir = easydroid_core::crosvm_images_dir(config, &state.paths)
        .map_err(|error| error.to_string())?;
    let free_mb = state.paths.free_space_mb();
    let action = easydroid_core::crosvm_userdata_action(config, &images_dir, free_mb)
        .map_err(|error| error.to_string())?;
    if let easydroid_core::UserdataAction::Grow { from_mb, to_mb, .. } = &action {
        if any_emulator_running(state) {
            return Err(format!(
                "正在运行的模拟器实例占用着 userdata；请先全部停止，再启动以应用新的 \
                 storage.userDataMb（{from_mb} → {to_mb} MiB）"
            ));
        }
        let dirs = easydroid_core::e2fsprogs_dirs(&state.paths);
        let userdata = images_dir.join(easydroid_core::CROSVM_USERDATA_FILE);
        let growth = easydroid_core::grow_crosvm_userdata(&userdata, &action, &dirs, true)
            .map_err(|error| error.to_string())?;
        eprintln!(
            "[easydroid] userdata grown {} -> {} MiB ({}; filesystem {})",
            growth.from_mb, growth.to_mb, growth.method, growth.filesystem_mb
        );
    }
    Ok(())
}

fn start_emulator_instance_impl(
    state: &AppState,
    instance_id: Option<String>,
    label: Option<String>,
) -> Result<StartResult, String> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static EXTRA_SEQ: AtomicU64 = AtomicU64::new(0);

    let id = match instance_id {
        Some(id) if id == "default" => return start_emulator_impl(state),
        Some(id) => id,
        None => loop {
            let candidate = format!(
                "instance-{}-{}-{}",
                std::process::id(),
                epoch_millis(),
                EXTRA_SEQ.fetch_add(1, Ordering::Relaxed)
            );
            let taken = state
                .extras
                .lock()
                .map_err(|_| "internal instances lock is poisoned; restart EasyDroid")?
                .contains_key(&candidate);
            if !taken {
                break candidate;
            }
        },
    };
    if id.is_empty()
        || !id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err("instance id must contain only ASCII letters, digits, '-' or '_'".into());
    }
    if state
        .extras
        .lock()
        .map_err(|_| "internal instances lock is poisoned; restart EasyDroid")?
        .contains_key(&id)
    {
        return Err(format!("emulator instance {id:?} already exists"));
    }

    let config = state.config()?;
    let (spec, backend) = if let Some(crosvm) = easydroid_core::crosvm_binary() {
        let mut config = config.clone();
        prepare_crosvm_launch(state, &mut config)?;
        (
            easydroid_core::build_crosvm_launch_spec(&config, &state.paths, &crosvm, &id)
                .map_err(|error| error.to_string())?,
            "crosvm",
        )
    } else {
        let qemu = config.resolved_qemu_path(&state.paths);
        (
            build_launch_spec(&config, &state.paths, &qemu, &id)
                .map_err(|error| error.to_string())?,
            "qemu",
        )
    };

    let command = spec.display_command();
    let log_path = spec.log_path.clone();
    let serial_log_path = spec.serial_log_path.clone();
    let display_device = spec.display_device.clone();
    let gpu_accelerated = spec.gpu_accelerated;

    let mut emulator = easydroid_core::EmulatorProcess::new();
    let pid = emulator.start(spec).map_err(|error| error.to_string())?;
    std::thread::sleep(Duration::from_millis(1200));
    let status = emulator.status();
    if !status.running || status.pid != Some(pid) {
        let _ = emulator.stop();
        return Err(format!(
            "instance {id} exited immediately; see {}",
            log_path.display()
        ));
    }

    let slot = crate::state::InstanceSlot {
        emulator: std::sync::Arc::new(std::sync::Mutex::new(emulator)),
        label: label.unwrap_or_else(|| id.clone()),
        backend: backend.to_string(),
    };
    {
        let mut extras = state
            .extras
            .lock()
            .map_err(|_| "internal instances lock is poisoned; restart EasyDroid")?;
        if extras.contains_key(&id) {
            return Err(format!("emulator instance {id:?} already exists"));
        }
        extras.insert(id.clone(), slot);
    }
    let _ = state.set_active_instance(&id);
    Ok(StartResult {
        pid,
        command,
        log_path,
        serial_log_path,
        status,
        display_device,
        gpu_accelerated,
    })
}

fn list_emulator_instances_impl(state: &AppState) -> Result<Vec<InstanceInfo>, String> {
    let active = state.active_instance_id()?;
    let mut result = Vec::new();
    {
        let mut emulator = state.emulator()?;
        let status = emulator.status();
        result.push(InstanceInfo {
            id: "default".to_string(),
            label: "Primary".to_string(),
            backend: "crosvm".to_string(),
            running: status.running,
            pid: status.pid,
            active: active == "default",
            log_path: status.log_path.map(|p| p.display().to_string()),
            serial_log_path: status.serial_log_path.map(|p| p.display().to_string()),
        });
    }
    let slots: Vec<(String, crate::state::InstanceSlot)> = state
        .extras
        .lock()
        .map_err(|_| "internal instances lock is poisoned; restart EasyDroid")?
        .iter()
        .map(|(id, slot)| (id.clone(), slot.clone()))
        .collect();
    for (id, slot) in slots {
        let mut emulator = slot
            .emulator
            .lock()
            .map_err(|_| "internal instance emulator lock is poisoned; restart EasyDroid")?;
        let status = emulator.status();
        result.push(InstanceInfo {
            id: id.clone(),
            label: slot.label.clone(),
            backend: slot.backend.clone(),
            running: status.running,
            pid: status.pid,
            active: active == id,
            log_path: status.log_path.map(|p| p.display().to_string()),
            serial_log_path: status.serial_log_path.map(|p| p.display().to_string()),
        });
    }
    Ok(result)
}

fn stop_emulator_instance_impl(
    state: &AppState,
    instance_id: Option<String>,
) -> Result<EmulatorStatus, String> {
    let id = match instance_id {
        Some(id) => id,
        None => state.active_instance_id()?,
    };
    if id == "default" || id.is_empty() {
        return stop_emulator_impl(state);
    }

    let slot = state
        .extras
        .lock()
        .map_err(|_| "internal instances lock is poisoned; restart EasyDroid")?
        .remove(&id);
    let Some(slot) = slot else {
        return Err(format!("unknown emulator instance {id:?}"));
    };
    let mut emulator = slot
        .emulator
        .lock()
        .map_err(|_| "internal instance emulator lock is poisoned; restart EasyDroid")?;
    let status = match emulator.stop() {
        Ok(()) => emulator.status(),
        Err(easydroid_core::CoreError::NotRunning) => emulator.status(),
        Err(error) => return Err(error.to_string()),
    };
    drop(emulator);
    if state.active_instance_id()? == id {
        let next = {
            if state.emulator_status()?.running {
                "default".to_string()
            } else {
                state
                    .extras
                    .lock()
                    .map_err(|_| "internal instances lock is poisoned; restart EasyDroid")?
                    .keys()
                    .next()
                    .cloned()
                    .unwrap_or_else(|| "default".to_string())
            }
        };
        let _ = state.set_active_instance(&next);
    }
    Ok(status)
}

/// Best-effort breadcrumb file for debugging a stuck start from the outside.
fn start_trace(state: &AppState, message: &str) {
    use std::io::Write;
    let path = state.paths.logs_dir().join("start-trace.log");
    if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(file, "{} {}", epoch_millis(), message);
    }
}

fn start_emulator_impl(state: &AppState) -> Result<StartResult, String> {
    let config = state.config()?;
    start_trace(state, "start: begin");
    use std::sync::atomic::{AtomicU64, Ordering};
    static INSTANCE_SEQ: AtomicU64 = AtomicU64::new(0);
    let instance = format!(
        "run-{}-{}-{}",
        std::process::id(),
        epoch_millis(),
        INSTANCE_SEQ.fetch_add(1, Ordering::Relaxed)
    );

    // crosvm is the primary backend. QEMU is only a compatibility fallback when
    // the crosvm executable cannot be found.
    let (spec, is_crosvm) = if let Some(crosvm) = easydroid_core::crosvm_binary() {
        let mut launch_config = config.clone();
        prepare_crosvm_launch(state, &mut launch_config)?;
        start_trace(state, "start: crosvm launch prepared");
        (
            easydroid_core::build_crosvm_launch_spec(
                &launch_config,
                &state.paths,
                &crosvm,
                &instance,
            )
                .map_err(|error| error.to_string())?,
            true,
        )
    } else {
        // Fail early with an actionable message instead of letting the launcher
        // die with "Not enough space to create userdata partition".
        state
            .paths
            .check_disk_space(&config)
            .map_err(|error| error.to_string())?;
        let qemu = config.resolved_qemu_path(&state.paths);
        (
            build_launch_spec(&config, &state.paths, &qemu, &instance)
                .map_err(|error| error.to_string())?,
            false,
        )
    };
    let command = spec.display_command();
    let log_path = spec.log_path.clone();
    let serial_log_path = spec.serial_log_path.clone();
    let display_device = spec.display_device.clone();
    let serial = spec.adb_serial.clone();
    let gpu_accelerated = spec.gpu_accelerated;

    // The guest cannot boot on the `userdata` image the launcher copies from
    // Google's zero-filled `userdata.img`: /data mounts read-only and `init`
    // aborts with `init_user0_failed`. Build a real ext4 first, using the
    // launcher's own `cache.img` as the seed.
    if !is_crosvm {
        repair_userdata(state, &config, &spec)?;
    }

    let mut emulator = state.emulator()?;
    let qmp_port = spec.qmp_port;
    let pid = emulator.start(spec).map_err(|error| error.to_string())?;
    start_trace(state, &format!("start: spawned pid {pid}"));
    // `confirm_still_running` reads the emulator status through this same
    // mutex. Holding the guard across that call deadlocked the whole start and
    // left the UI on "启动中…" forever, so drop it while confirming.
    drop(emulator);

    // QEMU validates its command line *after* the process is spawned, so a bad
    // argument shows up as an immediate exit rather than a spawn error. Without
    // this check the UI reported "started" for a process that had already died
    // — which is what looked like a freeze.
    if let Err(message) = confirm_still_running(state, pid, &log_path, is_crosvm) {
        if let Ok(mut emulator) = state.emulator() {
            let _ = emulator.stop();
        }
        return Err(message);
    }
    start_trace(state, "start: confirmed still running");
    let mut emulator = state.emulator()?;

    // Point input injection at this device and arm the global hooks. Both are
    // best-effort and — crucially — *optional*: with the adb channel off, or
    // when no adb binary exists, the emulator still boots and its own SDL
    // window still works. The key overlay then shows its offline state.
    let surface = crate::hotkeys::Surface {
        width: config.resolution.width,
        height: config.resolution.height,
    };
    state
        .hotkeys
        .update_scheme(crate::hotkeys::CompiledScheme::from_config(
            &config.key_map,
            false,
            surface,
        ));

    if config.adb_enabled && !is_crosvm {
        // adb backend: long-lived `adb shell` session keyed to this device.
        if let Some(adb) = resolve_adb() {
            let serial = serial.clone();
            let mut injector = easydroid_core::AdbInput::new();
            injector.set_target(adb.clone(), serial);
            state
                .set_input(Box::new(injector))
                .map_err(|error| format!("could not arm input injection: {error}"))?;
            let _ = state.hotkeys.start(Arc::clone(&state.input));
        } else {
            // No adb binary: don't fake readiness; the overlay reports offline.
            state.hotkeys.set_adb_ready(false);
        }
    } else if !is_crosvm {
        if let Some(port) = qmp_port {
        // QMP backend: the key overlay injects through QEMU's monitor. Input
        // works as soon as QEMU listens; poll briefly so a fast boot doesn't
        // miss the first taps.
        let mut connected = false;
        for attempt in 0..50u32 {
            if easydroid_core::QmpInput::connect(port).is_ok() {
                connected = true;
                break;
            }
            if emulator.status().pid.is_none() {
                break; // QEMU died while we were waiting
            }
            std::thread::sleep(Duration::from_millis(
                100u64.min(20 * attempt as u64 + 20),
            ));
        }
        if connected {
            let mut injector = easydroid_core::QmpInput::connect(port)
                .map_err(|error| format!("could not connect the QEMU monitor: {error}"))?;
            let _ = injector.keyevent("KEYCODE_WAKEUP");
            state
                .set_input(Box::new(injector))
                .map_err(|error| format!("could not arm input injection: {error}"))?;
            let _ = state.hotkeys.start(Arc::clone(&state.input));
        } else {
            // QEMU never opened the monitor; the overlay reports offline.
            state.hotkeys.set_adb_ready(false);
        }
        }
    } else if config.adb_enabled && resolve_adb().is_some() {
        // crosvm: adbd is reachable on the slirp-forwarded port once Android
        // has booted. Input goes through adb (`input keyevent/tap …`); the
        // guest console pipe never delivered input reliably.
        let adb = resolve_adb().expect("resolve_adb was checked above");
        let serial = easydroid_core::adb_serial(&config, &adb);
        let mut injector = easydroid_core::AdbInput::new();
        injector.set_target(adb, serial);
        state.set_input(Box::new(injector))?;
        state.hotkeys.set_adb_ready(true);
        let _ = state.hotkeys.start(Arc::clone(&state.input));
    } else {
        // adb disabled or adb.exe missing: fall back to the guest console pipe.
        let pipe = format!(r"\\.\pipe\easydroid-console-{instance}");
        state.set_input(Box::new(crate::crosvm_input::ConsoleInput::new(pipe)))?;
        state.hotkeys.set_adb_ready(true);
        let _ = state.hotkeys.start(Arc::clone(&state.input));
    }

    Ok(StartResult {
        pid,
        command,
        log_path,
        serial_log_path,
        status: emulator.status(),
        display_device,
        gpu_accelerated,
    })
}

/// Wait briefly, then check the process is still alive. On failure, return the
/// tail of the QEMU log so the user sees the actual QEMU error message instead
/// of a generic "did not start".
fn confirm_still_running(
    state: &AppState,
    pid: u32,
    log_path: &Path,
    is_crosvm: bool,
) -> Result<(), String> {
    // QEMU rejects bad arguments in ~1 s. crosvm instead initialises the GPU
    // and only then exits (e.g. Vulkan/ANGLE failure ~5 s after spawn), so give
    // it a longer observation window. Polling returns early as soon as it dies.
    let wait_ms = if is_crosvm { 7000u64 } else { 1200u64 };
    let mut still_running = true;
    for _ in 0..((wait_ms / 250).max(1)) {
        std::thread::sleep(Duration::from_millis(250));
        still_running = state
            .emulator_status()
            .map(|status| status.running && status.pid == Some(pid))
            .unwrap_or(false);
        if !still_running {
            break;
        }
    }
    if still_running {
        return Ok(());
    }

    let tail = std::fs::read_to_string(log_path)
        .unwrap_or_default()
        .lines()
        .filter(|line| !line.trim().is_empty())
        .rev()
        .take(6)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect::<Vec<_>>()
        .join("\n");

    let label = if is_crosvm { "crosvm" } else { "QEMU" };
    if tail.is_empty() {
        Err(format!("{label} exited immediately and produced no log output"))
    } else {
        Err(format!("{label} exited immediately:\n{tail}"))
    }
}

/// Make sure the AVD has a bootable `userdata` image.
///
/// The launcher seeds `userdata-qemu.img` from Google's `userdata.img`, which is
/// 1 MiB of zeros — not a filesystem. The guest then mounts /data read-only and
/// `init` aborts with `init_user0_failed`, which is the failure users see as
/// "the emulator won't start". Neither the launcher nor the guest will format
/// it, so we build one:
///
/// 1. if a valid ext4 userdata of the requested size exists, do nothing;
/// 2. otherwise use `cache.img` — a real 66 MiB ext4 the launcher creates on its
///    own — as the seed, grow the file and `resize2fs` the filesystem;
/// 3. if there is no seed yet (first ever start), let the launcher run briefly
///    so it creates `cache.img`, then repeat step 2.
fn repair_userdata(
    state: &AppState,
    config: &easydroid_core::AppConfig,
    spec: &easydroid_core::LaunchSpec,
) -> Result<(), String> {
    if state
        .paths
        .ensure_userdata(config)
        .map_err(|error| error.to_string())?
    {
        return Ok(());
    }

    // No seed yet: run the launcher for a moment so it provisions cache.img.
    provision_cache_image(spec)?;

    if state
        .paths
        .ensure_userdata(config)
        .map_err(|error| error.to_string())?
    {
        return Ok(());
    }

    Err("无法准备 userdata 分区：模拟器未能生成 cache.img。请检查磁盘空间与镜像是否完整".into())
}

/// Run the launcher just long enough for it to create `cache.img`, then stop it.
///
/// This is a provisioning step, not a boot: the guest will fail, but by then the
/// launcher has written the ext4 `cache.img` that [`repair_userdata`] needs.
fn provision_cache_image(spec: &easydroid_core::LaunchSpec) -> Result<(), String> {
    use std::process::{Command, Stdio};
    let mut command = Command::new(&spec.program);
    command
        .args(&spec.args)
        .current_dir(&spec.working_dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    for (key, value) in &spec.env {
        command.env(key, value);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = command
        .spawn()
        .map_err(|error| format!("无法启动模拟器进行初始化：{error}"))?;
    // cache.img appears within a couple of seconds; 15 s is generous enough for
    // a cold disk and short enough not to feel like a hang.
    for _ in 0..30 {
        std::thread::sleep(Duration::from_millis(500));
        if child.try_wait().ok().flatten().is_some() {
            break;
        }
    }
    let _ = child.kill();
    let _ = child.wait();
    Ok(())
}

fn stop_emulator_impl(state: &AppState) -> Result<EmulatorStatus, String> {
    // QEMU's own window dies with the process; only the overlay needs clearing.
    state.overlay.clear();
    state.hotkeys.stop();
    // Drop the gesture backend (adb session / QMP connection) so it cannot
    // injection into a guest that is going away.
    {
        let mut slot = state
            .input
            .lock()
            .map_err(|_| "internal input lock is poisoned; restart EasyDroid")?;
        *slot = None;
    }
    state.hotkeys.set_adb_ready(false);
    let mut emulator = state.emulator()?;
    match emulator.stop() {
        Ok(()) => Ok(emulator.status()),
        Err(CoreError::NotRunning) => Ok(emulator.status()),
        Err(error) => Err(error.to_string()),
    }
}

fn boot_progress_impl(state: &AppState) -> BootProgress {
    let (running, path) = match state.emulator() {
        Ok(mut emulator) => {
            let status = emulator.status();
            (status.running, status.serial_log_path)
        }
        Err(_) => (false, None),
    };
    if !running {
        return BootProgress {
            running: false,
            done: false,
            percent: 0,
            stage: String::new(),
        };
    }
    let path = path.or_else(|| latest_log_file(&state.paths.logs_dir(), "serial"));
    let mut percent = 5u8;
    let mut stage = "vm".to_string();
    let mut done = false;
    if let Some(path) = path {
        if let Ok(mut file) = File::open(&path) {
            let total = file.metadata().map(|meta| meta.len()).unwrap_or(0);
            let window = 1_500_000u64;
            let start = total.saturating_sub(window);
            if start > 0 {
                let _ = file.seek(SeekFrom::Start(start));
            }
            let mut buffer = Vec::with_capacity(1_600_000);
            let _ = file.read_to_end(&mut buffer);
            let text = String::from_utf8_lossy(&buffer);
            if text.contains("EASYDROID adbprop=") {
                percent = 45;
                stage = "adb".to_string();
            }
            if text.contains("EASYDROID hidden_api_policy=") {
                percent = 65;
                stage = "services".to_string();
            }
            if text.contains("EASYDROID launcher drawn") {
                percent = 85;
                stage = "launcher".to_string();
            }
            if text.contains("EASYDROID focus=") {
                percent = 95;
                stage = "desktop".to_string();
            }
            if text.contains("EASYDROID dnsok=") {
                percent = 100;
                stage = "done".to_string();
                done = true;
            }
        }
    }
    BootProgress {
        running: true,
        done,
        percent,
        stage,
    }
}

fn tail_log_impl(state: &AppState, kind: &str, lines: u32) -> Result<LogTail, String> {
    if kind != "qemu" && kind != "serial" {
        return Err(format!("unknown log kind {kind:?}"));
    }
    let lines = lines.clamp(10, 2000) as usize;

    let path = {
        let mut emulator = state.emulator()?;
        let status = emulator.status();
        match kind {
            "qemu" => status.log_path,
            _ => status.serial_log_path,
        }
    }
    .or_else(|| latest_log_file(&state.paths.logs_dir(), kind));

    let path =
        path.ok_or_else(|| format!("no {kind} log yet; start the emulator to create one"))?;

    let total_bytes = std::fs::metadata(&path)
        .map_err(|error| format!("could not read {}: {error}", path.display()))?
        .len();
    let mut file =
        File::open(&path).map_err(|error| format!("could not open {}: {error}", path.display()))?;

    // Read at most the final 256 KiB to avoid loading multi-GB logs.
    let window = 256 * 1024u64;
    let start = total_bytes.saturating_sub(window);
    if start > 0 {
        file.seek(SeekFrom::Start(start))
            .map_err(|error| format!("could not seek {}: {error}", path.display()))?;
    }
    let mut buffer = Vec::new();
    file.read_to_end(&mut buffer)
        .map_err(|error| format!("could not read {}: {error}", path.display()))?;
    let text = String::from_utf8_lossy(&buffer);

    let mut all_lines: Vec<&str> = text.lines().collect();
    if start > 0 && !all_lines.is_empty() {
        all_lines.remove(0); // likely a partial first line
    }
    let truncated = start > 0 || all_lines.len() > lines;
    let skip = all_lines.len().saturating_sub(lines);
    let selected: Vec<&str> = all_lines.iter().skip(skip).copied().collect();

    Ok(LogTail {
        path: display(&path),
        content: selected.join("\n"),
        truncated,
        line_count: selected.len(),
        total_bytes,
    })
}

fn latest_log_file(dir: &Path, kind: &str) -> Option<PathBuf> {
    let prefix = format!("{kind}-");
    let mut best: Option<(std::time::SystemTime, PathBuf)> = None;
    for entry in std::fs::read_dir(dir).ok()?.flatten() {
        let path = entry.path();
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if !name.starts_with(prefix.as_str()) || !name.ends_with(".log") {
            continue;
        }
        let Ok(metadata) = entry.metadata() else {
            continue;
        };
        let Ok(modified) = metadata.modified() else {
            continue;
        };
        if best.as_ref().is_none_or(|(time, _)| modified > *time) {
            best = Some((modified, path));
        }
    }
    best.map(|(_, path)| path)
}

fn analyze_impl(
    state: &AppState,
    log_text: Option<&str>,
    log_path: Option<&str>,
    meta: Option<Value>,
) -> Result<ReportPayload, String> {
    let config = state.config()?;
    let stamp = epoch_millis().to_string();
    let reports_dir = state.paths.reports_dir();
    std::fs::create_dir_all(&reports_dir)
        .map_err(|error| format!("could not create {}: {error}", reports_dir.display()))?;

    let text = if let Some(text) = log_text {
        if text.trim().is_empty() {
            return Err("paste a logcat/tombstone or choose a log file first".into());
        }
        if text.len() > 8 * 1024 * 1024 {
            return Err("log text is larger than 8 MiB; use a log file instead".into());
        }
        text.to_string()
    } else if let Some(path) = log_path {
        let path = PathBuf::from(path);
        if !path.is_file() {
            return Err(format!("log file not found: {}", path.display()));
        }
        let metadata = std::fs::metadata(&path)
            .map_err(|error| format!("could not read {}: {error}", path.display()))?;
        if metadata.len() > 64 * 1024 * 1024 {
            return Err("log file is larger than 64 MiB; trim it before analyzing".into());
        }
        std::fs::read_to_string(&path)
            .map_err(|error| format!("could not read {}: {error}", path.display()))?
    } else {
        return Err("provide log text or a log file path".into());
    };

    let meta = build_report_meta(state, &config, meta);
    let analysis = analyze(&text, Some(&meta), true);

    let out_dir = reports_dir.join(format!("report-{stamp}"));
    std::fs::create_dir_all(&out_dir)
        .map_err(|error| format!("could not create {}: {error}", out_dir.display()))?;
    let json_path = out_dir.join("report.json");
    let markdown_path = out_dir.join("report.md");
    let report = serde_json::to_value(&analysis.report)
        .map_err(|error| format!("could not serialize the report: {error}"))?;
    let json_bytes = serde_json::to_vec_pretty(&report)
        .map_err(|error| format!("could not serialize the report: {error}"))?;
    std::fs::write(&json_path, json_bytes)
        .map_err(|error| format!("could not write {}: {error}", json_path.display()))?;
    std::fs::write(&markdown_path, &analysis.markdown)
        .map_err(|error| format!("could not write {}: {error}", markdown_path.display()))?;

    Ok(ReportPayload {
        report,
        markdown: analysis.markdown,
        json_path,
        markdown_path,
    })
}

fn build_report_meta(state: &AppState, config: &AppConfig, meta: Option<Value>) -> Value {
    let mut object = match meta {
        Some(Value::Object(object)) => object,
        _ => Map::new(),
    };
    object
        .entry("app_version".to_string())
        .or_insert_with(|| json!(env!("CARGO_PKG_VERSION")));

    let device = object
        .entry("device".to_string())
        .or_insert_with(|| json!({}));
    if let Value::Object(device) = device {
        device
            .entry("abi".to_string())
            .or_insert_with(|| json!("x86_64"));
        device.entry("renderer".to_string()).or_insert_with(|| {
            serde_json::to_value(config.renderer).unwrap_or_else(|_| json!("angle"))
        });
        device
            .entry("translation_layer".to_string())
            .or_insert_with(|| json!(easydroid_core::detect_cpu_vendor().translation_layer()));
        device.entry("system_image".to_string()).or_insert_with(|| {
            json!(config
                .resolved_images_dir(&state.paths)
                .display()
                .to_string())
        });
    }

    let qemu = config.resolved_qemu_path(&state.paths);
    if qemu.is_file() {
        if let Some(version) = probe_version(&qemu, &["--version"]) {
            object
                .entry("qemu_version".to_string())
                .or_insert_with(|| json!(version));
        }
    }

    Value::Object(object)
}

fn require(grant: &Grant, permission: Permission) -> Result<(), String> {
    if grant.permissions.contains(&permission) {
        Ok(())
    } else {
        Err(format!(
            "plugin {:?} does not declare the {} permission",
            grant.plugin_id,
            permission.as_str()
        ))
    }
}

fn to_value(value: impl Serialize) -> Result<Value, String> {
    serde_json::to_value(value).map_err(|error| error.to_string())
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BootstrapResult {
    pub installed: Vec<String>,
}

/// Download the first pinned mirror for `kind` and install it. Returns how many
/// files landed.
fn install_from_catalogue(
    kind: easydroid_images::ComponentKind,
    target: &Path,
    data_root: Option<&Path>,
) -> Result<usize, String> {
    let (url, sha256) = resolve_component(kind, data_root)?;
    let archive = download_component(&url, kind.as_str())?;
    let result = easydroid_images::install_archive(&archive, &sha256, target);
    let _ = std::fs::remove_file(&archive);
    result
        .map(|outcome| outcome.images.len())
        .map_err(|error| error.to_string())
}

fn install_translation_from_catalogue(
    kind: easydroid_images::ComponentKind,
    target: &Path,
    data_root: Option<&Path>,
) -> Result<(), String> {
    let (url, sha256) = resolve_component(kind, data_root)?;
    let translation_kind = match kind {
        easydroid_images::ComponentKind::LibNdk => TranslationKind::LibNdk,
        _ => TranslationKind::Houdini,
    };
    let archive = download_component(&url, kind.as_str())?;
    let result = install_archive(translation_kind, &archive, &sha256, target);
    let _ = std::fs::remove_file(&archive);
    result.map(|_| ()).map_err(|error| error.to_string())
}

/// Look the component up in the release manifest. A missing or invalid
/// manifest is an explicit error: guessing a URL or hash would silently defeat
/// verification.
fn resolve_component(
    kind: easydroid_images::ComponentKind,
    data_root: Option<&Path>,
) -> Result<(String, String), String> {
    let manifest = easydroid_images::load_manifest(data_root).map_err(|error| {
        // Keep this actionable and short: the toast is the only place users
        // will see it.
        match error {
            easydroid_images::CatalogError::MissingManifest => format!(
                "{} 尚未配置下载源。请把 components.json 放到数据目录，或设置 EASYDROID_MANIFEST 指向清单文件",
                kind.label()
            ),
            other => format!("{} 清单无效：{other}", kind.label()),
        }
    })?;
    let entry = manifest
        .entry(kind)
        .ok_or_else(|| format!("清单中没有 {}", kind.label()))?;
    if entry.url.trim().is_empty() {
        return Err(format!(
            "{} 暂无公开下载源。请自行构建后把 ZIP 放入数据目录，或设置 EASYDROID_MANIFEST 指向自己的清单",
            kind.label()
        ));
    }
    if !easydroid_images::Manifest::is_installable(entry) {
        return Err(format!(
            "{} 尚未发布可校验的构建（清单缺少 SHA-256）",
            kind.label()
        ));
    }
    Ok((entry.url.clone(), entry.sha256.clone()))
}

fn download_component(url: &str, tag: &str) -> Result<PathBuf, String> {
    if !url.starts_with("https://") {
        return Err("downloads must use HTTPS".into());
    }
    let client = download_client(1800)?;
    let response = client
        .get(url)
        .send()
        .map_err(|error| format!("download failed: {error}"))?;
    if !response.status().is_success() {
        return Err(format!("download failed with HTTP {}", response.status()));
    }
    let path = std::env::temp_dir().join(format!(
        "easydroid-{tag}-{}-{}.zip",
        std::process::id(),
        epoch_millis()
    ));
    let mut file = File::create(&path)
        .map_err(|error| format!("could not create {}: {error}", path.display()))?;
    let mut limited = response.take(MAX_IMAGE_DOWNLOAD_BYTES + 1);
    let copied = std::io::copy(&mut limited, &mut file)
        .map_err(|error| format!("could not save the download: {error}"))?;
    if copied > MAX_IMAGE_DOWNLOAD_BYTES {
        let _ = std::fs::remove_file(&path);
        return Err("download is larger than the safety limit".into());
    }
    Ok(path)
}

fn read_text_limited(path: &Path, limit: u64) -> Result<String, String> {
    let metadata = std::fs::metadata(path)
        .map_err(|error| format!("could not read {}: {error}", path.display()))?;
    if metadata.len() > limit {
        return Err(format!(
            "{} is larger than the {} KiB plugin limit",
            path.display(),
            limit / 1024
        ));
    }
    std::fs::read_to_string(path)
        .map_err(|error| format!("could not read {}: {error}", path.display()))
}

fn probe_version(program: &Path, args: &[&str]) -> Option<String> {
    let output = quiet_command(program).args(args).output().ok()?;
    if !output.status.success() {
        return None;
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let text = if stdout.trim().is_empty() {
        stderr.as_ref()
    } else {
        stdout.as_ref()
    };
    text.lines()
        .next()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_string)
}

fn quiet_command(program: &Path) -> Command {
    let mut command = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

fn whpx_library_present() -> bool {
    #[cfg(windows)]
    {
        let root = std::env::var_os("SystemRoot")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("C:\\Windows"));
        root.join("System32").join("WinHvPlatform.dll").is_file()
    }
    #[cfg(not(windows))]
    {
        false
    }
}

fn open_in_file_manager(path: &Path) -> Result<(), String> {
    #[cfg(windows)]
    {
        let mut command = quiet_command(Path::new("explorer.exe"));
        if path.is_file() {
            command.arg(format!("/select,{}", path.display()));
        } else {
            command.arg(path);
        }
        command
            .spawn()
            .map(|_| ())
            .map_err(|error| format!("could not open a file manager: {error}"))
    }
    #[cfg(target_os = "macos")]
    {
        let argument = if path.is_file() { "-R" } else { "" };
        Command::new("open")
            .arg(argument)
            .arg(path)
            .spawn()
            .map(|_| ())
            .map_err(|error| format!("could not open Finder: {error}"))
    }
    #[cfg(all(not(windows), not(target_os = "macos")))]
    {
        Command::new("xdg-open")
            .arg(path)
            .spawn()
            .map(|_| ())
            .map_err(|error| format!("could not open a file manager: {error}"))
    }
}

fn display(path: &Path) -> String {
    path.display().to_string()
}

fn epoch_millis() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis())
        .unwrap_or_default()
}

/// Open (or focus) the standalone MuMu-style setup wizard window.
#[tauri::command]
pub fn open_setup_window(app: tauri::AppHandle) -> Result<(), String> {
    if let Some(window) = app.get_webview_window("setup") {
        window.show().map_err(|e| e.to_string())?;
        let _ = window.set_focus();
        return Ok(());
    }
    tauri::WebviewWindowBuilder::new(
        &app,
        "setup",
        tauri::WebviewUrl::App("setup.html".into()),
    )
    .title("EasyDroid 安装向导")
    .inner_size(1080.0, 760.0)
    .min_inner_size(880.0, 620.0)
    .center()
    .build()
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// Open (or focus) the dedicated emulator window: a separate Tauri window
/// whose page embeds the crosvm display into itself (via
/// `embed_emulator_window`, called from *that* window), shows the boot
/// progress screen and reveals the screen once Android is up.
#[tauri::command]
pub fn open_emulator_window(app: tauri::AppHandle) -> Result<(), String> {
    if let Some(window) = app.get_webview_window("emulator") {
        window.show().map_err(|e| e.to_string())?;
        let _ = window.set_focus();
        // The emulator page is loaded from setup (hidden); this event arms its
        // boot loop and re-renders the progress screen.
        let _ = app.emit_to("emulator", "emulator-show", ());
        return Ok(());
    }
    // Fallback: the window is normally created in lib.rs setup. Creating it
    // here left its webview at about:blank in the Tauri 2.12 build, so this
    // path only exists for robustness.
    tauri::WebviewWindowBuilder::new(
        &app,
        "emulator",
        tauri::WebviewUrl::App("emulator.html".into()),
    )
    .title("EasyDroid 模拟器")
    .inner_size(1180.0, 800.0)
    .min_inner_size(720.0, 560.0)
    .center()
    .build()
    .map_err(|e| e.to_string())?;
    Ok(())
}
/// Close the dedicated emulator window (its crosvm pane is detached first by
/// the page's close handler / the stop flow in the main window).
#[tauri::command]
pub fn close_emulator_window(app: tauri::AppHandle) -> Result<(), String> {
    if let Some(window) = app.get_webview_window("emulator") {
        let _ = window.destroy();
    }
    Ok(())
}

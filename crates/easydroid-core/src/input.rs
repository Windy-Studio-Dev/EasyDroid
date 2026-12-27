// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 EasyDroid contributors

//! Input injection for the key overlay.
//!
//! The key overlay translates host input into Android gestures. Gestures can
//! reach the guest through two channels:
//!
//! - **adb** ([`AdbInput`]): `adb shell input`, the same path MuMu-style
//!   mappers use. It needs no agent inside the guest and works as soon as the
//!   device is reachable — but it requires the adb channel to be enabled and
//!   an adb binary on disk.
//! - **QEMU monitor** ([`QmpInput`]): QEMU's QMP `input-send-event`, used for
//!   a standalone `qemu-system-x86_64` when the adb channel is switched off
//!   (`config.adb_enabled == false`). It injects straight into the guest's
//!   virtio-keyboard/tablet devices, so input keeps working with no adb at all.
//!
//! Both implement the [`InputSink`] trait; the desktop shell picks one at
//! start time and the injector thread drives it uniformly.
//!
//! `adb shell input` costs a process spawn (~40 ms on Windows), which is too
//! slow for aiming or rapid taps. [`AdbInput`] therefore keeps one long-lived
//! `adb shell` process and writes commands to its stdin, which brings a tap
//! down to a single write. [`QmpInput`] similarly holds one TCP connection to
//! QEMU's QMP socket and sends one JSON command per gesture.
//!
//! All values are numbers and validated keycode names; nothing user-supplied is
//! ever interpolated into a shell string or an unvalidated QMP command.

use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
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

/// A sink the key overlay can inject gestures into. Both backends implement
/// it; the desktop shell chooses one per run and never cares which is live.
pub trait InputSink: Send + std::any::Any {
    /// Tap at a normalised position (0..1 of the emulator surface).
    fn tap(&mut self, width: u32, height: u32, x: f32, y: f32) -> CoreResult<()>;
    /// Swipe between two normalised positions.
    fn swipe(
        &mut self,
        width: u32,
        height: u32,
        from: SurfacePoint,
        to: SurfacePoint,
        duration_ms: u32,
    ) -> CoreResult<()>;
    /// One Android key event.
    fn keyevent(&mut self, keycode: &str) -> CoreResult<()>;

    /// Type literal ASCII text (adb only; other backends report unsupported).
    fn input_text(&mut self, _text: &str) -> CoreResult<()> {
        Err(CoreError::InvalidConfig(
            "this input backend cannot type text; connect adb".into(),
        ))
    }
    fn keycombination(&mut self, _keycodes: &[&str]) -> CoreResult<()> {
        Err(CoreError::InvalidConfig(
            "this input backend cannot send key combinations; connect adb".into(),
        ))
    }
}

/// A persistent `adb shell` session plus the serial it talks to.
#[derive(Debug, Default)]
pub struct AdbInput {
    adb: Option<PathBuf>,
    serial: String,
    shell: Option<Child>,
    stdin: Option<std::io::BufWriter<ChildStdin>>,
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

    fn ensure_shell(&mut self) -> CoreResult<&mut std::io::BufWriter<ChildStdin>> {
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
            self.stdin = Some(std::io::BufWriter::new(stdin));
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

    /// Type literal text into the focused field (`input text <arg>`). Only
    /// printable ASCII without spaces is accepted; the argument is passed
    /// verbatim because `input text` already percent-encodes URIs.
    pub fn text(&mut self, text: &str) -> CoreResult<()> {
        crate::keymap::validate_text(text)?;
        self.send(&format!("input text {}", text.trim()))
    }

    /// Send several commands as one `adb shell` round trip. Used for key
    /// combinations (Shift+A / Alt+Tab), where separate `input keyevent`
    /// calls would let the modifier be released first.
    pub fn keycombination(&mut self, keycodes: &[&str]) -> CoreResult<()> {
        if keycodes.is_empty() {
            return Err(CoreError::InvalidConfig(
                "a key combination needs at least one keycode".into(),
            ));
        }
        for keycode in keycodes {
            validate_keycode(keycode)?;
        }
        self.send(&format!("input keycombination {}", keycodes.join(" ")))
    }
}

impl Drop for AdbInput {
    fn drop(&mut self) {
        self.reset();
    }
}

impl InputSink for AdbInput {
    fn tap(&mut self, width: u32, height: u32, x: f32, y: f32) -> CoreResult<()> {
        AdbInput::tap(self, width, height, x, y)
    }

    fn swipe(
        &mut self,
        width: u32,
        height: u32,
        from: SurfacePoint,
        to: SurfacePoint,
        duration_ms: u32,
    ) -> CoreResult<()> {
        AdbInput::swipe(self, width, height, from, to, duration_ms)
    }

    fn keyevent(&mut self, keycode: &str) -> CoreResult<()> {
        AdbInput::keyevent(self, keycode)
    }

    fn input_text(&mut self, text: &str) -> CoreResult<()> {
        AdbInput::text(self, text)
    }

    fn keycombination(&mut self, keycodes: &[&str]) -> CoreResult<()> {
        AdbInput::keycombination(self, keycodes)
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

/// QEMU's virtual tablet reports coordinates in this range (0..=0x7fff);
/// QEMU scales them to the guest's surface.
const QMP_AXIS_MAX: u32 = 0x7fff;

/// Input injection through QEMU's QMP `input-send-event` — the backend used
/// when the adb channel is switched off.
///
/// The guest sees a `virtio-keyboard` (key events) and a `virtio-tablet`
/// (absolute-position touch), which QEMU drives natively over the monitor. No
/// adb server, no port forward, no guest agent: this is QEMU's own input path.
///
/// Coordinates are sent as absolute positions in `0..=0x7fff`, the range QEMU's
/// virtual tablet accepts; the guest scales them to its display. Keys are
/// `qcode` names, mapped from `KEYCODE_*` by [`qcode_for_key`].
#[derive(Debug)]
pub struct QmpInput {
    writer: TcpStream,
    reader: BufReader<TcpStream>,
}

impl QmpInput {
    /// Connect to a QEMU that is listening with `-qmp tcp:127.0.0.1:{port}`.
    pub fn connect(port: u16) -> CoreResult<Self> {
        TcpStream::connect(("127.0.0.1", port))
            .map_err(|error| CoreError::Qmp(format!("could not connect: {error}")))
            .and_then(|stream| Self::from_stream(stream, port))
    }

    fn from_stream(stream: TcpStream, port: u16) -> CoreResult<Self> {
        let writer = stream
            .try_clone()
            .map_err(|error| CoreError::Qmp(format!("could not clone the monitor socket: {error}")))?;
        writer
            .set_write_timeout(Some(Duration::from_secs(2)))
            .ok();
        stream.set_read_timeout(Some(Duration::from_millis(500))).ok();
        let mut input = Self {
            writer,
            reader: BufReader::new(stream),
        };
        input.handshake().map_err(|error| {
            CoreError::Qmp(format!("QEMU monitor on port {port} rejected the handshake: {error}"))
        })?;
        Ok(input)
    }

    /// QMP starts with a greeting, then expects `qmp_capabilities` before any
    /// other command. Swallow the greeting, enable capabilities, and drain
    /// that reply so the socket never fills up.
    fn handshake(&mut self) -> CoreResult<()> {
        let mut line = String::new();
        let _ = self.reader.read_line(&mut line);
        self.send_raw(r#"{"execute":"qmp_capabilities"}"#)?;
        self.drain();
        Ok(())
    }

    fn send_raw(&mut self, command: &str) -> CoreResult<()> {
        self.writer
            .write_all(command.as_bytes())
            .and_then(|_| self.writer.write_all(b"\n"))
            .and_then(|_| self.writer.flush())
            .map_err(|error| CoreError::Qmp(format!("could not write to the monitor: {error}")))
    }

    fn drain(&mut self) {
        let mut line = String::new();
        loop {
            line.clear();
            match self.reader.read_line(&mut line) {
                Ok(0) | Err(_) => break,
                Ok(_) if line.trim().is_empty() => continue,
                Ok(_) => break,
            }
        }
    }

    fn send_events(&mut self, events: &str) -> CoreResult<()> {
        self.send_raw(&format!(
            r#"{{"execute":"input-send-event","arguments":{{"events":{events}}}}}"#
        ))?;
        self.drain();
        Ok(())
    }

    fn send_key(&mut self, qcode: &str, down: bool) -> CoreResult<()> {
        self.send_events(&format!(
            r#"[{{"type":"key","data":{{"down":{down},"key":{{"type":"qcode","data":"{qcode}"}}}}}}]"#
        ))
    }
}

impl InputSink for QmpInput {
    fn tap(&mut self, width: u32, height: u32, x: f32, y: f32) -> CoreResult<()> {
        let (px, py) = qmp_pixel(width, height, x, y);
        // Move, press, release — one round trip, one drain.
        self.send_raw(&format!(
            r#"{{"execute":"input-send-event","arguments":{{"events":[
                {{"type":"abs","data":{{"axis":"x","value":{px}}}}},
                {{"type":"abs","data":{{"axis":"y","value":{py}}}}},
                {{"type":"btn","data":{{"down":true,"button":"left"}}}},
                {{"type":"btn","data":{{"down":false,"button":"left"}}}}
            ]}}}}"#
        ))?;
        self.drain();
        Ok(())
    }

    fn swipe(
        &mut self,
        width: u32,
        height: u32,
        from: SurfacePoint,
        to: SurfacePoint,
        duration_ms: u32,
    ) -> CoreResult<()> {
        let (x1, y1) = qmp_pixel(width, height, from.x, from.y);
        let (x2, y2) = qmp_pixel(width, height, to.x, to.y);
        // Press, move in ~16 ms frames over the requested duration, release.
        let steps = (duration_ms / 16).clamp(4, 40);
        for step in 0..=steps {
            let t = step as f32 / steps as f32;
            let mx = (x1 as f32 + (x2 as f32 - x1 as f32) * t).round() as u32;
            let my = (y1 as f32 + (y2 as f32 - y1 as f32) * t).round() as u32;
            let mut events = format!(
                r#"{{"type":"abs","data":{{"axis":"x","value":{mx}}}}},{{"type":"abs","data":{{"axis":"y","value":{my}}}}}"#
            );
            if step == 0 {
                events.push_str(r#",{"type":"btn","data":{"down":true,"button":"left"}}"#);
            }
            if step == steps {
                events.push_str(r#",{"type":"btn","data":{"down":false,"button":"left"}}"#);
            }
            self.send_events(&events)?;
            if step < steps {
                std::thread::sleep(Duration::from_millis(
                    (duration_ms / steps).clamp(4, 50).into(),
                ));
            }
        }
        Ok(())
    }

    fn keyevent(&mut self, keycode: &str) -> CoreResult<()> {
        validate_keycode(keycode)?;
        let Some(qcode) = qcode_for_key(keycode.trim()) else {
            return Err(CoreError::InvalidConfig(format!(
                "{keycode} is not supported over the QEMU monitor; enable adb or use a different key"
            )));
        };
        self.send_key(&qcode, true)?;
        self.send_key(&qcode, false)
    }
}

fn qmp_pixel(width: u32, height: u32, x: f32, y: f32) -> (u32, u32) {
    // Normalise to QEMU's tablet range. `width`/`height` only keep the aspect
    // ratio sensible when the caller's values are odd; QEMU scales internally.
    let _ = width;
    let _ = height;
    let px = (x.clamp(0.0, 1.0) * QMP_AXIS_MAX as f32).round() as u32;
    let py = (y.clamp(0.0, 1.0) * QMP_AXIS_MAX as f32).round() as u32;
    (px, py)
}

/// Map an Android `KEYCODE_*` name to QEMU's `qcode` name. Unmapped keys
/// return `None`: better to refuse than to inject the wrong key.
fn qcode_for_key(keycode: &str) -> Option<String> {
    match keycode {
        "KEYCODE_BACK" | "KEYCODE_ESCAPE" => Some("esc".into()),
        "KEYCODE_HOME" => Some("home".into()),
        "KEYCODE_MENU" => Some("menu".into()),
        "KEYCODE_ENTER" | "KEYCODE_NUMPAD_ENTER" => Some("ret".into()),
        "KEYCODE_TAB" => Some("tab".into()),
        "KEYCODE_SPACE" => Some("spc".into()),
        "KEYCODE_DEL" | "KEYCODE_FORWARD_DEL" => Some("backspace".into()),
        "KEYCODE_DPAD_UP" => Some("up".into()),
        "KEYCODE_DPAD_DOWN" => Some("down".into()),
        "KEYCODE_DPAD_LEFT" => Some("left".into()),
        "KEYCODE_DPAD_RIGHT" => Some("right".into()),
        "KEYCODE_MOVE_HOME" => Some("home".into()),
        "KEYCODE_MOVE_END" => Some("end".into()),
        "KEYCODE_PAGE_UP" => Some("pgup".into()),
        "KEYCODE_PAGE_DOWN" => Some("pgdn".into()),
        "KEYCODE_CAPS_LOCK" => Some("caps_lock".into()),
        "KEYCODE_NUM_LOCK" => Some("num_lock".into()),
        "KEYCODE_SHIFT_LEFT" => Some("shift".into()),
        "KEYCODE_SHIFT_RIGHT" => Some("shift_r".into()),
        "KEYCODE_CTRL_LEFT" => Some("ctrl".into()),
        "KEYCODE_CTRL_RIGHT" => Some("ctrl_r".into()),
        "KEYCODE_ALT_LEFT" => Some("alt".into()),
        "KEYCODE_ALT_RIGHT" => Some("alt_r".into()),
        "KEYCODE_MINUS" => Some("minus".into()),
        "KEYCODE_EQUALS" => Some("equal".into()),
        "KEYCODE_COMMA" => Some("comma".into()),
        "KEYCODE_PERIOD" => Some("dot".into()),
        "KEYCODE_SEMICOLON" => Some("semicolon".into()),
        "KEYCODE_APOSTROPHE" => Some("apostrophe".into()),
        "KEYCODE_GRAVE" => Some("grave_accent".into()),
        "KEYCODE_SLASH" => Some("slash".into()),
        "KEYCODE_BACKSLASH" => Some("backslash".into()),
        "KEYCODE_LEFT_BRACKET" => Some("bracketleft".into()),
        "KEYCODE_RIGHT_BRACKET" => Some("bracketright".into()),
        "KEYCODE_WAKEUP" => Some("wakeup".into()),
        "KEYCODE_POWER" => Some("power".into()),
        "KEYCODE_SLEEP" => Some("sleep".into()),
        _ => {
            // Single-character Android keycodes (KEYCODE_A..KEYCODE_Z and
            // KEYCODE_0..KEYCODE_9) map onto their qcode letter/digit. Longer
            // names like KEYCODE_VOLUME_UP must NOT be caught here: the first
            // character would be mapped to a wrong qcode ("v" for volume).
            let rest = keycode.strip_prefix("KEYCODE_")?;
            if rest.len() == 1 {
                let letter = rest.chars().next()?;
                if letter.is_ascii_uppercase() {
                    return Some(letter.to_ascii_lowercase().to_string());
                }
                if letter.is_ascii_digit() {
                    return Some(letter.to_string());
                }
            }
            None
        }
    }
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

    #[test]
    fn qmp_keycode_mapping_covers_common_keys() {
        assert_eq!(qcode_for_key("KEYCODE_BACK"), Some("esc".into()));
        assert_eq!(qcode_for_key("KEYCODE_DPAD_UP"), Some("up".into()));
        assert_eq!(qcode_for_key("KEYCODE_SPACE"), Some("spc".into()));
        assert_eq!(qcode_for_key("KEYCODE_A"), Some("a".into()));
        assert_eq!(qcode_for_key("KEYCODE_Z"), Some("z".into()));
        assert_eq!(qcode_for_key("KEYCODE_5"), Some("5".into()));
        assert_eq!(qcode_for_key("KEYCODE_0"), Some("0".into()));
        assert_eq!(qcode_for_key("KEYCODE_VOLUME_UP"), None);
    }

    #[test]
    fn qmp_coordinates_fit_the_tablet_range() {
        const _: () = assert!(QMP_AXIS_MAX <= 0x7fff);
        let (x0, y0) = qmp_pixel(1280, 720, 0.0, 0.0);
        let (x1, y1) = qmp_pixel(1280, 720, 1.0, 1.0);
        assert_eq!((x0, y0), (0, 0));
        assert_eq!((x1, y1), (QMP_AXIS_MAX, QMP_AXIS_MAX));
    }

    /// A tiny QMP server that echoes the greeting, replies to
    /// `qmp_capabilities` and counts `input-send-event` commands.
    struct FakeQmp {
        // Kept alive so the listener keeps accepting connections.
        _listener: std::net::TcpListener,
        port: u16,
        events: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
    }

    impl FakeQmp {
        fn start() -> Self {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
            let port = listener.local_addr().expect("addr").port();
            let keep_alive = listener.try_clone().expect("clone");
            let events = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
            let events_clone = std::sync::Arc::clone(&events);
            std::thread::spawn(move || {
                for stream in listener.incoming() {
                    let mut stream = match stream {
                        Ok(stream) => stream,
                        Err(_) => continue,
                    };
                    let events = std::sync::Arc::clone(&events_clone);
                    std::thread::spawn(move || {
                        use std::io::{BufRead, BufReader, Write};
                        let mut reader = BufReader::new(stream.try_clone().expect("clone"));
                        let mut line = String::new();
                        let _ = reader.read_line(&mut line); // greeting
                        let _ = stream.write_all(b"{\"QMP\":{\"version\":{}}}\n");
                        let _ = stream.flush();
                        loop {
                            line.clear();
                            if reader.read_line(&mut line).unwrap_or(0) == 0 {
                                break;
                            }
                            let trimmed = line.trim();
                            if trimmed.contains("qmp_capabilities") {
                                let _ = stream.write_all(b"{\"return\":{}}\n");
                                let _ = stream.flush();
                            } else if trimmed.contains("input-send-event") {
                                events
                                    .lock()
                                    .unwrap_or_else(|error| error.into_inner())
                                    .push(trimmed.to_string());
                                let _ = stream.write_all(b"{\"return\":{}}\n");
                                let _ = stream.flush();
                            }
                        }
                    });
                }
            });
            FakeQmp {
                _listener: keep_alive,
                port,
                events,
            }
        }

        fn port(&self) -> u16 {
            self.port
        }

        fn command_count(&self) -> usize {
            self.events
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .len()
        }
    }

    #[test]
    fn qmp_input_sends_tap_events_over_the_wire() {
        let server = FakeQmp::start();
        let mut input = QmpInput::connect(server.port()).expect("connect");
        input.tap(1280, 720, 0.5, 0.5).expect("tap");
        assert_eq!(server.command_count(), 1);
    }

    #[test]
    fn qmp_input_rejects_unmapped_keys() {
        let server = FakeQmp::start();
        let mut input = QmpInput::connect(server.port()).expect("connect");
        // Unmapped keys must fail cleanly instead of injecting something wrong.
        assert!(input.keyevent("KEYCODE_VOLUME_UP").is_err());
        // Mapped keys work.
        input.keyevent("KEYCODE_ENTER").expect("enter");
        assert_eq!(server.command_count(), 2);
    }
}

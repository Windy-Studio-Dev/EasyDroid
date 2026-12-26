// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 EasyDroid contributors

//! Gesture injection for the crosvm backend.
//!
//! `commands.rs` installs this sink in the crosvm branch, where there is no
//! adb shell and no QMP monitor.  On Windows crosvm's `--input ... path=FIFO`
//! is Linux-only: `platform_create_input_event_config` ignores the `path`
//! field and feeds the virtio-input devices from crosvm's own window-message
//! pipeline instead.  What *is* available everywhere is the guest console
//! serial that the launch spec already creates:
//!
//!   --serial type=namedpipe,path=\\.\pipe\easydroid-console-{instance},console
//!
//! crosvm is the named-pipe server and Android's init runs the console shell
//! on /dev/console.  This sink connects as a client and writes the same
//! `input tap/swipe/keyevent` commands the harness console daemon uses.
//!
//! The console output has to be drained: a named pipe whose buffer fills
//! would block the guest shell, and therefore the next gesture.  A reader
//! thread does that for as long as the connection lives.

use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::sync::Mutex;
use std::thread;

use easydroid_core::{validate_keycode, CoreError, CoreResult, InputSink, SurfacePoint};

/// An [`InputSink`] that types `input ...` commands into the guest console.
pub struct ConsoleInput {
    pipe: String,
    file: Mutex<Option<File>>,
}

impl ConsoleInput {
    /// `pipe` is the named-pipe path crosvm listens on as a server, e.g.
    /// `\\.\pipe\easydroid-console-<instance>`.
    pub fn new(pipe: impl Into<String>) -> Self {
        Self {
            pipe: pipe.into(),
            file: Mutex::new(None),
        }
    }

    fn open(&self) -> CoreResult<File> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&self.pipe)
            .map_err(|error| {
                CoreError::InvalidConfig(format!("could not open {}: {error}", self.pipe))
            })?;
        // Drain the shell's output forever: if nobody reads it, the pipe
        // buffer fills up and the guest shell blocks on its next prompt.
        if let Ok(mut reader) = file.try_clone() {
            let _ = thread::Builder::new()
                .name("easydroid-console-drain".into())
                .spawn(move || {
                    let mut buf = [0u8; 4096];
                    loop {
                        match reader.read(&mut buf) {
                            Ok(0) | Err(_) => break,
                            Ok(_) => {}
                        }
                    }
                });
        }
        Ok(file)
    }

    fn send(&self, line: &str) -> CoreResult<()> {
        let mut slot = self
            .file
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if slot.is_none() {
            *slot = Some(self.open()?);
        }
        let file = slot.as_mut().expect("connected just above");
        // A bare newline first: wakes the console shell if its prompt did not
        // end with one (same trick as the harness console daemon).
        let payload = format!("\n{line}\n");
        let result = file
            .write_all(payload.as_bytes())
            .and_then(|()| file.flush());
        if let Err(error) = result {
            // The pipe is broken (VM stopped, console restarted): drop it so
            // the next gesture reconnects.
            *slot = None;
            return Err(CoreError::InvalidConfig(format!(
                "console write failed: {error}"
            )));
        }
        Ok(())
    }
}

impl InputSink for ConsoleInput {
    fn tap(&mut self, width: u32, height: u32, x: f32, y: f32) -> CoreResult<()> {
        let (px, py) = pixel(width, height, x, y);
        self.send(&format!("input tap {px} {py}"))
    }

    fn swipe(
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
        self.send(&format!(
            "input swipe {px1} {py1} {px2} {py2} {duration}"
        ))
    }

    fn keyevent(&mut self, keycode: &str) -> CoreResult<()> {
        validate_keycode(keycode)?;
        self.send(&format!("input keyevent {}", keycode.trim()))
    }
}

/// Normalised (0..1) surface coordinate -> device pixel, clamped to the panel.
fn pixel(width: u32, height: u32, x: f32, y: f32) -> (u32, u32) {
    let w = width.max(1) as f32;
    let h = height.max(1) as f32;
    let px = (x.clamp(0.0, 1.0) * (w - 1.0)).round().max(0.0) as u32;
    let py = (y.clamp(0.0, 1.0) * (h - 1.0)).round().max(0.0) as u32;
    (px, py)
}

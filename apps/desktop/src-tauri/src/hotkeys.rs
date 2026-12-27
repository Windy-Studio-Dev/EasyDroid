// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 EasyDroid contributors

//! Global input capture for the key overlay.
//!
//! The emulator window belongs to QEMU, so the app's webview never receives the
//! keystrokes the user aims at the game. Mapping therefore has to happen above
//! the window stack: a low-level keyboard hook (`WH_KEYBOARD_LL`) sees every
//! key before it reaches the focused window and swallows only the keys a scheme
//! actually binds, so every other key keeps working normally.
//!
//! Hook callbacks run on the thread that installed them and must return fast —
//! Windows removes a hook that blocks. They therefore only push an [`Action`]
//! onto a channel; a worker thread performs the adb injections serially.
//!
//! Mouse capture is opt-in (`capture_mouse`): when it is on, pointer motion
//! drives the scheme's aim/fire bindings instead of being forwarded to the
//! guest twice.

use std::collections::HashMap;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use easydroid_core::{
    CastMode, DirectionMode, InputSink, KeyBinding, KeyKind, KeyMapConfig, SwipeDirection,
    TriggerMode,
};
use easydroid_core::AdbInput;

/// The emulator surface size in device pixels, needed to turn percentages into
/// `adb input` coordinates.
#[derive(Debug, Clone, Copy)]
pub struct Surface {
    pub width: u32,
    pub height: u32,
}

impl Default for Surface {
    fn default() -> Self {
        Self {
            width: 1280,
            height: 720,
        }
    }
}

/// One thing the worker should do. Everything is pre-resolved so the hook
/// callback never touches configuration or locks it does not own.
#[derive(Debug, Clone)]
pub enum Action {
    Tap {
        x: f32,
        y: f32,
    },
    Swipe {
        x1: f32,
        y1: f32,
        x2: f32,
        y2: f32,
        ms: u32,
    },
    Key {
        keycode: String,
    },
    /// Type literal ASCII text into the focused guest field.
    Text {
        text: String,
    },
    /// Several keycodes as one chord (Shift+A, Alt+Tab, …).
    Combination {
        keycodes: Vec<String>,
    },
}

/// A binding compiled into something the worker can execute immediately.
#[derive(Debug, Clone)]
struct Compiled {
    kind: KeyKind,
    x: f32,
    y: f32,
    radius: f32,
    distance: f32,
    duration_ms: u32,
    count: u32,
    interval_ms: u32,
    direction: SwipeDirection,
    direction_mode: DirectionMode,
    /// 技能施法 release timing. Stored for the manual mode, which arms on the
    /// first press and casts on the second; that path is driven by the hook.
    #[allow(dead_code)]
    cast_mode: CastMode,
    keycode: String,
    text: String,
    /// Raw trigger key name from the scheme (`Shift+A`, `F1`, …).
    key: String,
    trigger: TriggerMode,
    /// 视角移动 step, as a fraction of the surface.
    step: f32,
    /// 准星/观察 region half-size, as a fraction of the surface.
    axis_x: f32,
    #[allow(dead_code)]
    axis_y: f32,
    sensitivity: f32,
    /// Direction-pad keys, resolved per direction.
    dpad: Option<(String, String, String, String)>,
}

impl Compiled {
    fn from(binding: &KeyBinding) -> Self {
        Self {
            kind: binding.kind,
            x: binding.x / 100.0,
            y: binding.y / 100.0,
            radius: binding.radius / 100.0,
            distance: binding.distance / 100.0,
            duration_ms: binding.duration_ms,
            count: binding.count,
            interval_ms: binding.interval_ms,
            direction: binding.direction,
            direction_mode: binding.direction_mode,
            cast_mode: binding.cast_mode,
            keycode: binding.keycode.clone(),
            text: binding.text.clone(),
            key: binding.key.clone(),
            trigger: binding.trigger,
            step: binding.step / 100.0,
            axis_x: binding.axis_x / 100.0,
            axis_y: binding.axis_y / 100.0,
            sensitivity: binding.sensitivity,
            dpad: (binding.kind == KeyKind::Dpad || binding.kind == KeyKind::LeftStick).then(
                || {
                    (
                        binding.keys.up.clone(),
                        binding.keys.down.clone(),
                        binding.keys.left.clone(),
                        binding.keys.right.clone(),
                    )
                },
            ),
        }
    }

    /// Turn "the binding fired" into concrete injections.
    ///
    /// `aim` carries a pointer delta for the pointer-driven kinds; everything
    /// else ignores it. Kinds the backend cannot perform yet produce no action
    /// rather than a wrong one.
    fn actions(&self, surface: Surface, aim: Option<(f32, f32)>) -> Vec<Action> {
        let mut out = Vec::new();
        match self.kind {
            KeyKind::Tap | KeyKind::Fire | KeyKind::WalkRight => {
                out.push(Action::Tap {
                    x: self.x,
                    y: self.y,
                });
            }
            KeyKind::Repeat => {
                for _ in 0..self.count.max(1) {
                    out.push(Action::Tap {
                        x: self.x,
                        y: self.y,
                    });
                }
            }
            KeyKind::Swipe => {
                let (dx, dy) = self.direction.vector();
                out.push(Action::Swipe {
                    x1: self.x,
                    y1: self.y,
                    x2: self.x + dx * self.distance,
                    y2: self.y + dy * self.distance,
                    ms: self.duration_ms,
                });
            }
            KeyKind::Dpad | KeyKind::LeftStick => {
                let (dx, dy) = self.direction.vector();
                match self.direction_mode {
                    DirectionMode::Tap => out.push(Action::Tap {
                        x: self.x + dx * self.radius,
                        y: self.y + dy * self.radius,
                    }),
                    DirectionMode::Swipe => out.push(Action::Swipe {
                        x1: self.x,
                        y1: self.y,
                        x2: self.x + dx * self.radius,
                        y2: self.y + dy * self.radius,
                        ms: 120,
                    }),
                }
            }
            KeyKind::Aim | KeyKind::Observe | KeyKind::RightStick => {
                // Continuous pointer motion: the worker feeds deltas in.
                if let Some((dx, dy)) = aim {
                    let scale = self.sensitivity;
                    out.push(Action::Swipe {
                        x1: self.x,
                        y1: self.y,
                        x2: (self.x + dx * scale).clamp(0.0, 1.0),
                        y2: (self.y + dy * scale).clamp(0.0, 1.0),
                        ms: 24,
                    });
                }
            }
            KeyKind::ViewMove => {
                // Step the view in the configured direction.
                let (dx, dy) = self.direction.vector();
                out.push(Action::Swipe {
                    x1: self.x,
                    y1: self.y,
                    x2: (self.x + dx * self.step).clamp(0.0, 1.0),
                    y2: (self.y + dy * self.step).clamp(0.0, 1.0),
                    ms: 60,
                });
            }
            KeyKind::Cast => {
                // Direction follows the pointer when we have one.
                let (dx, dy) = aim.unwrap_or_else(|| self.direction.vector());
                let magnitude = (dx * dx + dy * dy).sqrt();
                let (vx, vy) = if magnitude < 0.001 {
                    let (ux, uy) = self.direction.vector();
                    (ux, uy)
                } else {
                    (dx / magnitude, dy / magnitude)
                };
                out.push(Action::Swipe {
                    x1: self.x,
                    y1: self.y,
                    x2: (self.x + vx * self.distance).clamp(0.0, 1.0),
                    y2: (self.y + vy * self.distance).clamp(0.0, 1.0),
                    ms: self.duration_ms,
                });
            }
            KeyKind::Scroll => {
                let (dx, dy) = self.direction.vector();
                out.push(Action::Swipe {
                    x1: self.x,
                    y1: self.y,
                    x2: (self.x + dx * self.distance).clamp(0.0, 1.0),
                    y2: (self.y + dy * self.distance).clamp(0.0, 1.0),
                    ms: 160,
                });
            }
            KeyKind::Zoom => {
                // A pinch is two opposing drags; adb's `input` cannot express it,
                // so zoom is approximated by a short swipe towards the centre.
                out.push(Action::Swipe {
                    x1: (self.x + self.axis_x).clamp(0.0, 1.0),
                    y1: self.y,
                    x2: self.x,
                    y2: self.y,
                    ms: 180,
                });
            }
            KeyKind::SystemKey => {
                // A key carrying literal text types it (adb `input text`);
                // otherwise a `+` in the key name forms a chord such as
                // `Shift+A` or `Alt+Tab`; a single name is a plain KEYCODE_*.
                if self.key.contains('+') {
                    let chord = host_chord(&self.key);
                    if !chord.is_empty() {
                        out.push(Action::Combination { keycodes: chord });
                    }
                } else if !self.text.trim().is_empty() {
                    out.push(Action::Text {
                        text: self.text.trim().to_string(),
                    });
                } else {
                    out.push(Action::Key {
                        keycode: self.keycode.clone(),
                    });
                }
            }
            // Gravity needs a guest sensor bridge this device model lacks.
            KeyKind::Gravity => {}
        }
        let _ = surface;
        out
    }
}

/// Everything the hook thread needs. Rebuilt whenever the scheme changes.
#[derive(Debug, Clone, Default)]
pub struct CompiledScheme {
    /// lowercase key name -> binding
    keys: HashMap<String, Compiled>,
    /// lowercase dpad direction key -> (binding, direction)
    dpad: HashMap<String, (Compiled, SwipeDirection)>,
    capture_mouse: bool,
    sensitivity: f32,
    surface: Surface,
}

impl CompiledScheme {
    pub fn from_config(config: &KeyMapConfig, capture_mouse: bool, surface: Surface) -> Self {
        let mut keys = HashMap::new();
        let mut dpad = HashMap::new();
        if let Some(scheme) = config.active_scheme() {
            for binding in &scheme.bindings {
                let compiled = Compiled::from(binding);
                match binding.kind {
                    KeyKind::Dpad => {
                        if let Some((up, down, left, right)) = &compiled.dpad {
                            for (name, direction) in [
                                (up, SwipeDirection::Up),
                                (down, SwipeDirection::Down),
                                (left, SwipeDirection::Left),
                                (right, SwipeDirection::Right),
                            ] {
                                if !name.trim().is_empty() {
                                    dpad.insert(
                                        name.to_ascii_lowercase(),
                                        (compiled.clone(), direction),
                                    );
                                }
                            }
                        }
                    }
                    _ => {
                        if !binding.key.trim().is_empty() {
                            // Chords (`Shift+A`): match on the single key part so
                            // pressing A while Shift is held also fires it.
                            let chord_trigger = binding.key.split('+').next_back().unwrap_or("").trim();
                            if binding.key.contains('+') && !chord_trigger.is_empty() {
                                keys.insert(binding.key.to_ascii_lowercase(), compiled.clone());
                                keys.insert(chord_trigger.to_ascii_lowercase(), compiled);
                            } else {
                                keys.insert(binding.key.to_ascii_lowercase(), compiled);
                            }
                        }
                    }
                }
            }
        }
        Self {
            keys,
            dpad,
            capture_mouse,
            sensitivity: config.sensitivity.clamp(0.1, 10.0),
            surface,
        }
    }

    pub fn is_bound(&self, key: &str) -> bool {
        let key = key.to_ascii_lowercase();
        self.keys.contains_key(&key) || self.dpad.contains_key(&key)
    }

    /// True when the scheme maps a host key (same lookup as the hook uses).
    pub fn binds(&self, name: &str) -> bool {
        self.is_bound(name)
    }
}

/// Host key name for a DOM `KeyboardEvent.code` (the physical key), or
/// `None` if it is not a host key a scheme can bind.
pub fn canonical_for_code(code: &str) -> Option<String> {
    if code.len() == 4 && code.starts_with("Key") && code.as_bytes()[3].is_ascii_uppercase() {
        return Some(code[3..].to_string());
    }
    if code.len() == 6 && code.starts_with("Digit") && code.as_bytes()[5].is_ascii_digit() {
        return Some(code[5..].to_string());
    }
    if code.len() == 7 && code.starts_with("Numpad") && code.as_bytes()[6].is_ascii_digit() {
        return Some(format!("Numpad{}", &code[6..]));
    }
    let name = match code {
        "Space" => "Space",
        "Escape" => "Escape",
        "Enter" => "Enter",
        "Tab" => "Tab",
        "Backspace" => "Backspace",
        "ArrowUp" => "Up",
        "ArrowDown" => "Down",
        "ArrowLeft" => "Left",
        "ArrowRight" => "Right",
        "ShiftLeft" => "ShiftLeft",
        "ShiftRight" => "ShiftRight",
        "ControlLeft" => "CtrlLeft",
        "ControlRight" => "CtrlRight",
        "AltLeft" => "AltLeft",
        "AltRight" => "AltRight",
        "PrintScreen" => "PrintScreen",
        "Insert" => "Insert",
        "Delete" => "Delete",
        "Minus" => "Minus",
        "Equal" => "Equal",
        "Comma" => "Comma",
        "Period" => "Period",
        "Slash" => "Slash",
        "Semicolon" => "Semicolon",
        "Quote" => "Quote",
        "Backquote" => "Backquote",
        "BracketLeft" => "BracketLeft",
        "BracketRight" => "BracketRight",
        "Backslash" => "Backslash",
        "NumpadMultiply" => "NumpadMultiply",
        "NumpadAdd" => "NumpadAdd",
        "NumpadSubtract" => "NumpadSubtract",
        "NumpadDecimal" => "NumpadDecimal",
        "NumpadDivide" => "NumpadDivide",
        "CapsLock" => "CapsLock",
        "NumLock" => "NumLock",
        "ScrollLock" => "ScrollLock",
        _ => "",
    };
    if !name.is_empty() {
        return Some(name.to_string());
    }
    // F1..F24
    let function = code.strip_prefix('F')?.parse::<u8>().ok()?;
    ((1..=24).contains(&function)).then(|| format!("F{function}"))
}

/// Host key name for a DOM `KeyboardEvent.key` (e.g. "ArrowUp",
/// "Control", "1", "w"), normalized to the hook's vocabulary.
pub fn canonical_for_key(key: &str) -> Option<String> {
    let lowercase = key.to_ascii_lowercase();
    let alias = match lowercase.as_str() {
        "arrowup" => Some("Up"),
        "arrowdown" => Some("Down"),
        "arrowleft" => Some("Left"),
        "arrowright" => Some("Right"),
        "control" => Some("ControlLeft"),
        "shift" => Some("ShiftLeft"),
        "alt" => Some("AltLeft"),
        "meta" | "os" | "win" | "process" => return None,
        " " | "spacebar" => Some("Space"),
        "esc" => Some("Escape"),
        "return" => Some("Enter"),
        "del" => Some("Delete"),
        _ => None,
    };
    if let Some(name) = alias {
        return Some(name.to_string());
    }
    canonical_key(key)
}

impl CompiledScheme {
    fn actions_for(&self, key: &str) -> Vec<Action> {
        let key = key.to_ascii_lowercase();
        if let Some((binding, direction)) = self.dpad.get(&key) {
            let mut directed = binding.clone();
            directed.direction = *direction;
            return directed.actions(self.surface, None);
        }
        self.keys
            .get(&key)
            .map(|binding| binding.actions(self.surface, None))
            .unwrap_or_default()
    }

    fn hold_interval(&self, key: &str) -> Option<Duration> {
        let key = key.to_ascii_lowercase();
        let binding = self
            .keys
            .get(&key)
            .or_else(|| self.dpad.get(&key).map(|(binding, _)| binding))?;
        (binding.trigger == TriggerMode::Hold)
            .then(|| Duration::from_millis(u64::from(binding.interval_ms.clamp(40, 500))))
    }

    /// Aim binding, if the scheme has one (used by the mouse hook).
    fn aim(&self) -> Option<&Compiled> {
        self.keys
            .values()
            .find(|binding| binding.kind == KeyKind::Aim)
    }

    fn fire(&self) -> Option<&Compiled> {
        self.keys
            .values()
            .find(|binding| binding.kind == KeyKind::Fire)
    }
}

/// Handle the app keeps; the hook thread reads `scheme` on every event.
#[derive(Debug, Clone, Default)]
pub struct HotkeyHandle {
    scheme: Arc<Mutex<CompiledScheme>>,
    sender: Arc<Mutex<Option<Sender<Job>>>>,
    running: Arc<Mutex<bool>>,
    adb_ready: Arc<Mutex<bool>>,
    /// True while the UI is waiting for the next host key (`点击绑定`). When
    /// set the low-level keyboard hook passes every key through untouched so
    /// the webview (not Android) receives it.
    capturing: Arc<Mutex<bool>>,
}

/// A unit of work for the injector thread.
#[derive(Debug)]
pub enum Job {
    Run(Vec<Action>),
    Repeat {
        actions: Vec<Action>,
        every: Duration,
        stop: Arc<Mutex<bool>>,
    },
}

impl HotkeyHandle {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn update_scheme(&self, scheme: CompiledScheme) {
        let mut slot = self
            .scheme
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        *slot = scheme;
    }

    /// The overlay calls this so a scheme can dim itself when input is gone.
    pub fn set_adb_ready(&self, ready: bool) {
        let mut slot = self
            .adb_ready
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        *slot = ready;
    }

    #[allow(dead_code)]
    pub fn adb_ready(&self) -> bool {
        *self
            .adb_ready
            .lock()
            .unwrap_or_else(|error| error.into_inner())
    }

    pub fn is_running(&self) -> bool {
        *self
            .running
            .lock()
            .unwrap_or_else(|error| error.into_inner())
    }

    /// Pause or resume keyboard capture in the hook thread.
    pub fn set_capture(&self, active: bool) {
        *self
            .capturing
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = active;
    }

    #[allow(dead_code)]
    pub fn is_capturing(&self) -> bool {
        *self
            .capturing
            .lock()
            .unwrap_or_else(|error| error.into_inner())
    }

    /// Install the hooks on a dedicated thread with its own message loop.
    ///
    /// `input` is the shared gesture backend — adb when the channel is on, the
    /// QEMU monitor otherwise. It is shared with the command layer so both the
    /// injector thread and one-shot injections use the same connection, and
    /// swapped out by the emulator start/stop lifecycle.
    pub fn start(&self, input: Arc<Mutex<Option<Box<dyn InputSink>>>>) -> Result<(), String> {
        if self.is_running() {
            return Ok(());
        }
        let (sender, receiver) = mpsc::channel::<Job>();
        {
            let mut slot = self
                .sender
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            *slot = Some(sender.clone());
        }

        // Injector thread: performs gestures serially, never blocks the hook.
        let adb_ready = Arc::clone(&self.adb_ready);
        let scheme = Arc::clone(&self.scheme);
        std::thread::Builder::new()
            .name("easydroid-inject".into())
            .spawn(move || injector_loop(receiver, input, adb_ready, scheme))
            .map_err(|error| format!("could not start the injector thread: {error}"))?;

        let running = Arc::clone(&self.running);
        *running.lock().unwrap_or_else(|error| error.into_inner()) = true;

        let scheme = Arc::clone(&self.scheme);
        let capturing = Arc::clone(&self.capturing);
        std::thread::Builder::new()
            .name("easydroid-hotkeys".into())
            .spawn(move || hook_thread(scheme, sender, running, capturing))
            .map_err(|error| format!("could not start the hotkey thread: {error}"))?;
        Ok(())
    }

    pub fn stop(&self) {
        {
            let mut slot = self
                .sender
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            *slot = None;
        }
        let mut running = self
            .running
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        *running = false;
    }
}

/// Perform actions serially. Pacing matters: input events arriving faster
/// than the guest can consume them are dropped by the input system.
fn injector_loop(
    receiver: Receiver<Job>,
    input: Arc<Mutex<Option<Box<dyn InputSink>>>>,
    ready: Arc<Mutex<bool>>,
    scheme: Arc<Mutex<CompiledScheme>>,
) {
    let mut last_repeat: Option<Instant> = None;
    loop {
        let job = match receiver.recv_timeout(Duration::from_millis(40)) {
            Ok(job) => job,
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        };
        let surface = {
            let guard = scheme.lock().unwrap_or_else(|error| error.into_inner());
            guard.surface
        };
        match job {
            Job::Run(actions) => {
                for action in actions {
                    // The backend is borrowed briefly per action. `Option` lets
                    // the emulator lifecycle drop it (stop) without
                    // disconnecting the hook thread.
                    let ok = input
                        .lock()
                        .unwrap_or_else(|error| error.into_inner())
                        .as_mut()
                        .is_some_and(|sink| perform(sink.as_mut(), surface, &action));
                    *ready.lock().unwrap_or_else(|error| error.into_inner()) = ok;
                }
            }
            Job::Repeat {
                actions,
                every,
                stop,
            } => {
                // Held keys repeat at their own cadence until released.
                loop {
                    if *stop.lock().unwrap_or_else(|error| error.into_inner()) {
                        break;
                    }
                    let now = Instant::now();
                    if last_repeat.is_none_or(|previous| now.duration_since(previous) >= every) {
                        let mut borrowed = input
                            .lock()
                            .unwrap_or_else(|error| error.into_inner());
                        if let Some(sink) = borrowed.as_mut() {
                            for action in &actions {
                                perform(sink.as_mut(), surface, action);
                            }
                        }
                        last_repeat = Some(now);
                    }
                    std::thread::sleep(Duration::from_millis(16));
                }
            }
        }
    }
}

fn perform(input: &mut dyn InputSink, surface: Surface, action: &Action) -> bool {
    use easydroid_core::SurfacePoint;
    let result = match action {
        Action::Tap { x, y } => input.tap(surface.width, surface.height, *x, *y),
        Action::Swipe { x1, y1, x2, y2, ms } => input.swipe(
            surface.width,
            surface.height,
            SurfacePoint::new(*x1, *y1),
            SurfacePoint::new(*x2, *y2),
            *ms,
        ),
        Action::Key { keycode } => input.keyevent(keycode),
        Action::Text { text } => input.input_text(text),
        Action::Combination { keycodes } => {
            let refs: Vec<&str> = keycodes.iter().map(String::as_str).collect();
            input.keycombination(&refs)
        }
    };
    result.is_ok()
}

/// The host key name a scheme uses, exactly as [`key_name`] reports it.
/// Used by the webview-bound injection command to accept exactly the key names
/// a scheme can hold (not raw Android keycodes).
pub fn canonical_key(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 32 {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    let canonical = match lower.as_str() {
        "esc" | "escape" => "Escape".to_string(),
        "backspace" | "back" => "Backspace".to_string(),
        "tab" => "Tab".to_string(),
        "enter" | "return" => "Enter".to_string(),
        "shift" => "Shift".to_string(),
        "shift_left" => "ShiftLeft".to_string(),
        "shift_right" => "ShiftRight".to_string(),
        "ctrl" | "control" | "ctrl_left" => "CtrlLeft".to_string(),
        "ctrl_right" => "CtrlRight".to_string(),
        "alt" | "alt_left" => "AltLeft".to_string(),
        "alt_right" => "AltRight".to_string(),
        "space" | "spacebar" => "Space".to_string(),
        "left" | "arrow_left" | "arrowleft" => "Left".to_string(),
        "up" | "arrow_up" | "arrowup" => "Up".to_string(),
        "right" | "arrow_right" | "arrowright" => "Right".to_string(),
        "down" | "arrow_down" | "arrowdown" => "Down".to_string(),
        "printscreen" => "PrintScreen".to_string(),
        "insert" => "Insert".to_string(),
        "delete" | "del" => "Delete".to_string(),
        "numlock" => "NumLock".to_string(),
        "scrolllock" => "ScrollLock".to_string(),
        "semicolon" => "Semicolon".to_string(),
        "equal" => "Equal".to_string(),
        "comma" => "Comma".to_string(),
        "minus" => "Minus".to_string(),
        "period" => "Period".to_string(),
        "slash" => "Slash".to_string(),
        "backquote" => "Backquote".to_string(),
        "bracketleft" => "BracketLeft".to_string(),
        "backslash" => "Backslash".to_string(),
        "bracketright" => "BracketRight".to_string(),
        "quote" => "Quote".to_string(),
        "numpadmultiply" => "NumpadMultiply".to_string(),
        "numpadadd" => "NumpadAdd".to_string(),
        "numpadsubtract" => "NumpadSubtract".to_string(),
        "numpaddecimal" => "NumpadDecimal".to_string(),
        "numpaddivide" => "NumpadDivide".to_string(),
        single if single.len() == 1 && (single.as_bytes()[0] as char).is_ascii_alphanumeric() => {
            single.to_ascii_uppercase()
        }
        function if function.starts_with('f') && function.len() <= 3 => {
            let number = function[1..].parse::<u8>().ok()?;
            if (1..=24).contains(&number) {
                format!("F{number}")
            } else {
                return None;
            }
        }
        numpad if numpad.starts_with("numpad") && numpad[6..].len() == 1 => {
            let digit = numpad[6..].parse::<u8>().ok()?;
            format!("Numpad{digit}")
        }
        _ => return None,
    };
    Some(canonical)
}

/// Host keys of a chord like `Shift+A`. Empty when any part is not a real host
/// key: sending only the modifiers would stick them in the guest.
fn host_chord(raw: &str) -> Vec<String> {
    let mut parts: Vec<&str> = raw.split('+').map(str::trim).collect();
    parts.retain(|part| !part.is_empty());
    let chord: Vec<String> = parts.iter().filter_map(|part| canonical_key(part)).collect();
    if chord.len() != parts.len() || chord.is_empty() {
        return Vec::new();
    }
    chord
}

/// Canonical host key (or `Shift+A`-style chord) → the Android keycodes the
/// guest pane should receive when the key is pressed with the guest focused and
/// no scheme binding claims it (the default single-key mapping used for typing
/// and navigation). The editor's "listening for the next key" capture is sent
/// to the webview instead and never goes through here.
///
/// `Escape` here means the PC key Escape, and Android has its own
/// KEYCODE_ESCAPE; the "Esc = Back" convenience is the default scheme's job
/// (the low-level hook intercepts it first on Windows). `F1`..`F12` keep
/// their Android F-keys (F1 volume down … F5 back etc.) when no scheme binds
/// them, so they are not swallowed silently.
fn guest_key_keycodes(name: &str) -> Vec<String> {
    // `Shift+A`: modifiers are aliases here, the trailing key must be a real
    // canonical host key.
    let parts: Vec<&str> = name.split('+').map(str::trim).filter(|part| !part.is_empty()).collect();
    if parts.len() > 1 {
        let converted: Vec<String> = parts
            .iter()
            .filter_map(|part| match part.to_ascii_lowercase().as_str() {
                "ctrl" | "control" => Some("KEYCODE_CTRL_LEFT".to_string()),
                "shift" => Some("KEYCODE_SHIFT_LEFT".to_string()),
                "alt" => Some("KEYCODE_ALT_LEFT".to_string()),
                _ => canonical_key(part).and_then(|key| keycode_for(&key)),
            })
            .collect();
        return if converted.len() == parts.len() {
            converted
        } else {
            Vec::new()
        };
    }
    let canonical = match canonical_key(name.trim()) {
        Some(key) => key,
        None => return Vec::new(),
    };
    keycode_for(&canonical).into_iter().collect()
}

/// One canonical host key name → Android keycode (or a single ASCII character).
/// `None` for keys with no guest counterpart.
fn keycode_for(canonical: &str) -> Option<String> {
    let code = match canonical {
        "Escape" => "KEYCODE_ESCAPE".to_string(),
        "Backspace" => "KEYCODE_DEL".to_string(),
        "Tab" => "KEYCODE_TAB".to_string(),
        "Enter" => "KEYCODE_ENTER".to_string(),
        "Space" => "KEYCODE_SPACE".to_string(),
        "Left" => "KEYCODE_DPAD_LEFT".to_string(),
        "Right" => "KEYCODE_DPAD_RIGHT".to_string(),
        "Up" => "KEYCODE_DPAD_UP".to_string(),
        "Down" => "KEYCODE_DPAD_DOWN".to_string(),
        "Insert" => "KEYCODE_INSERT".to_string(),
        "Delete" => "KEYCODE_FORWARD_DEL".to_string(),
        "Semicolon" => "KEYCODE_SEMICOLON".to_string(),
        "Equal" => "KEYCODE_EQUALS".to_string(),
        "Comma" => "KEYCODE_COMMA".to_string(),
        "Minus" => "KEYCODE_MINUS".to_string(),
        "Period" => "KEYCODE_PERIOD".to_string(),
        "Slash" => "KEYCODE_SLASH".to_string(),
        "Backquote" => "KEYCODE_GRAVE".to_string(),
        "BracketLeft" => "KEYCODE_LEFT_BRACKET".to_string(),
        "Backslash" => "KEYCODE_BACKSLASH".to_string(),
        "BracketRight" => "KEYCODE_RIGHT_BRACKET".to_string(),
        "Quote" => "KEYCODE_APOSTROPHE".to_string(),
        "NumpadAdd" => "KEYCODE_NUMPAD_ADD".to_string(),
        "NumpadSubtract" => "KEYCODE_NUMPAD_SUBTRACT".to_string(),
        "NumpadMultiply" => "KEYCODE_NUMPAD_MULTIPLY".to_string(),
        "NumpadDivide" => "KEYCODE_NUMPAD_DIVIDE".to_string(),
        "ShiftLeft" | "ShiftRight" => "KEYCODE_SHIFT_LEFT".to_string(),
        "CtrlLeft" | "CtrlRight" => "KEYCODE_CTRL_LEFT".to_string(),
        "AltLeft" | "AltRight" => "KEYCODE_ALT_LEFT".to_string(),
        single if single.len() == 1 && single.as_bytes()[0].is_ascii_alphanumeric() => {
            format!("KEYCODE_{}", single.to_ascii_uppercase())
        }
        function if function.len() >= 2 && function.len() <= 3 && function.starts_with('F') => {
            let number = function[1..].parse::<u8>().ok()?;
            if (1..=12).contains(&number) {
                format!("KEYCODE_F{number}")
            } else {
                return None;
            }
        }
        _ => return None,
    };
    Some(code)
}

/// A key the guest window should receive. `key` is a `KeyboardEvent.key`
/// (single character) or a `KeyboardEvent.code` (named key). Returns false
/// when the key has no guest counterpart so the webview's default action can
/// proceed.
///
/// `modifiers` are the host Ctrl/Shift/Alt flags held with the key. An Alt /
/// Ctrl combination is delivered as one `input keycombination` inside a single
/// `adb shell` round trip so the modifiers cannot drift apart.
pub fn send_guest_key(
    input: &mut AdbInput,
    key: &str,
    modifiers: &[&str],
) -> Result<bool, String> {
    let has_ctrl = modifiers.contains(&"ctrl");
    let has_shift = modifiers.contains(&"shift");
    let has_alt = modifiers.contains(&"alt");
    // `event.key` is the produced character (keeps shift state); fall back to
    // the physical `code` for keys whose key is a multi-character name.
    let single = {
        let mut chars = key.chars();
        match (chars.next(), chars.next()) {
            (Some(one), None)
                if one.is_ascii() && !one.is_ascii_control() && one != ' ' && !has_ctrl && !has_alt =>
            {
                Some(one)
            }
            _ => None,
        }
    };
    if let Some(ch) = single {
        // `input text` handles case for us and goes through the IME; keep the
        // letter as-is (printable ASCII, no spaces).
        return input
            .text(&ch.to_string())
            .map(|()| true)
            .map_err(|error| error.to_string());
    }
    let mut keycodes = guest_key_keycodes(key);
    if keycodes.is_empty() {
        return Ok(false);
    }
    if has_ctrl || has_alt || has_shift {
        let mut chord = Vec::new();
        if has_ctrl {
            chord.push("KEYCODE_CTRL_LEFT".to_string());
        }
        if has_alt {
            chord.push("KEYCODE_ALT_LEFT".to_string());
        }
        if has_shift && !matches!(keycodes.first().map(String::as_str), Some("KEYCODE_SHIFT_LEFT")) {
            chord.push("KEYCODE_SHIFT_LEFT".to_string());
        }
        chord.extend(keycodes);
        keycodes = chord;
    }
    if keycodes.len() == 1 {
        input
            .keyevent(&keycodes[0])
            .map_err(|error| error.to_string())?;
    } else {
        input
            .keycombination(&keycodes.iter().map(String::as_str).collect::<Vec<_>>())
            .map_err(|error| error.to_string())?;
    }
    Ok(true)
}

#[cfg(windows)]
mod hook_thread {
    //! Windows implementation: two low-level hooks plus a message pump.

    use super::*;

    const WH_KEYBOARD_LL: i32 = 13;
    const WH_MOUSE_LL: i32 = 14;
    const WM_KEYDOWN: usize = 0x0100;
    const WM_KEYUP: usize = 0x0101;
    const WM_SYSKEYDOWN: usize = 0x0104;
    const WM_SYSKEYUP: usize = 0x0105;
    const WM_MOUSEMOVE: usize = 0x0200;
    const WM_LBUTTONDOWN: usize = 0x0201;
    const WM_LBUTTONUP: usize = 0x0202;
    const WM_RBUTTONDOWN: usize = 0x0204;
    const WM_RBUTTONUP: usize = 0x0205;

    #[repr(C)]
    struct KbdLlHookStruct {
        vk_code: u32,
        scan_code: u32,
        flags: u32,
        time: u32,
        extra_info: usize,
    }

    #[repr(C)]
    struct MsLlHookStruct {
        pt_x: i32,
        pt_y: i32,
        mouse_data: u32,
        flags: u32,
        time: u32,
        extra_info: usize,
    }

    #[repr(C)]
    struct Msg {
        hwnd: isize,
        message: u32,
        w_param: usize,
        l_param: isize,
        time: u32,
        pt_x: i32,
        pt_y: i32,
        private: u32,
    }

    type HookProc = unsafe extern "system" fn(i32, usize, isize) -> isize;

    #[link(name = "user32")]
    extern "system" {
        fn SetWindowsHookExW(id_hook: i32, proc: HookProc, module: isize, thread_id: u32) -> isize;
        fn UnhookWindowsHookEx(hook: isize) -> i32;
        fn CallNextHookEx(hook: isize, code: i32, w_param: usize, l_param: isize) -> isize;
        fn GetMessageW(msg: *mut Msg, hwnd: isize, min: u32, max: u32) -> i32;
        fn TranslateMessage(msg: *const Msg) -> i32;
        fn DispatchMessageW(msg: *const Msg) -> isize;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetModuleHandleW(name: *const u16) -> isize;
        fn GetCurrentThreadId() -> u32;
    }

    /// State shared with the hook callbacks. Leaked deliberately: a hook can
    /// fire while the thread is unwinding, and the callback must never touch a
    /// freed pointer.
    struct HookState {
        scheme: Arc<Mutex<CompiledScheme>>,
        sender: Sender<Job>,
        held: Mutex<HashMap<String, Arc<Mutex<bool>>>>,
        aiming: Mutex<bool>,
        last_move: Mutex<Option<Instant>>,
        last_pointer: Mutex<(i32, i32)>,
        /// Shared with [`HotkeyHandle::capturing`]: while true every key goes
        /// to the foreground window untouched (binding capture / editor).
        capturing: Arc<Mutex<bool>>,
    }

    static mut STATE: *mut HookState = std::ptr::null_mut();

    fn state() -> &'static HookState {
        unsafe { &*STATE }
    }

    pub fn hook_thread(
        scheme: Arc<Mutex<CompiledScheme>>,
        sender: Sender<Job>,
        running: Arc<Mutex<bool>>,
        capturing: Arc<Mutex<bool>>,
    ) {
        let state = Box::new(HookState {
            scheme,
            sender,
            held: Mutex::new(HashMap::new()),
            aiming: Mutex::new(false),
            last_move: Mutex::new(None),
            last_pointer: Mutex::new((0, 0)),
            capturing,
        });
        let state = Box::leak(state);
        unsafe {
            STATE = state as *mut HookState;
        }

        let module = unsafe { GetModuleHandleW(std::ptr::null()) };
        let keyboard = unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, keyboard_proc, module, 0) };
        let mouse = unsafe { SetWindowsHookExW(WH_MOUSE_LL, mouse_proc, module, 0) };

        let mut message = Msg {
            hwnd: 0,
            message: 0,
            w_param: 0,
            l_param: 0,
            time: 0,
            pt_x: 0,
            pt_y: 0,
            private: 0,
        };
        loop {
            if !*running.lock().unwrap_or_else(|error| error.into_inner()) {
                break;
            }
            // A short timeout keeps the loop responsive to `stop()` without a
            // second synchronisation primitive.
            let result = unsafe { GetMessageW(&mut message, 0, 0, 0) };
            if result <= 0 {
                break;
            }
            unsafe {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
        unsafe {
            if keyboard != 0 {
                UnhookWindowsHookEx(keyboard);
            }
            if mouse != 0 {
                UnhookWindowsHookEx(mouse);
            }
        }
        let _ = unsafe { GetCurrentThreadId() };
    }

    /// Map a virtual-key code to the name a scheme uses.
    fn key_name(vk: u32) -> Option<String> {
        let name = match vk {
            0x08 => "Backspace",
            0x09 => "Tab",
            0x0D => "Enter",
            0x10 => "Shift",
            0x11 => "Ctrl",
            0x12 => "Alt",
            0x1B => "Escape",
            0x20 => "Space",
            0x25 => "Left",
            0x26 => "Up",
            0x27 => "Right",
            0x28 => "Down",
            0x2C => "PrintScreen",
            0x2D => "Insert",
            0x2E => "Delete",
            0x30..=0x39 => return Some(char::from(b'0' + (vk - 0x30) as u8).to_string()),
            0x41..=0x5A => return Some(char::from(b'A' + (vk - 0x41) as u8).to_string()),
            0x60..=0x69 => return Some(format!("Numpad{}", vk - 0x60)),
            0x6A => "NumpadMultiply",
            0x6B => "NumpadAdd",
            0x6D => "NumpadSubtract",
            0x6E => "NumpadDecimal",
            0x6F => "NumpadDivide",
            0x70..=0x87 => return Some(format!("F{}", vk - 0x6F)),
            0x90 => "NumLock",
            0x91 => "ScrollLock",
            0xA0 => "ShiftLeft",
            0xA1 => "ShiftRight",
            0xA2 => "CtrlLeft",
            0xA3 => "CtrlRight",
            0xA4 => "AltLeft",
            0xA5 => "AltRight",
            0xBA => "Semicolon",
            0xBB => "Equal",
            0xBC => "Comma",
            0xBD => "Minus",
            0xBE => "Period",
            0xBF => "Slash",
            0xC0 => "Backquote",
            0xDB => "BracketLeft",
            0xDC => "Backslash",
            0xDD => "BracketRight",
            0xDE => "Quote",
            _ => return None,
        };
        Some(name.to_string())
    }

    unsafe extern "system" fn keyboard_proc(code: i32, w_param: usize, l_param: isize) -> isize {
        if code < 0 {
            return CallNextHookEx(0, code, w_param, l_param);
        }
        let state = state();
        let info = &*(l_param as *const KbdLlHookStruct);
        let Some(name) = key_name(info.vk_code) else {
            return CallNextHookEx(0, code, w_param, l_param);
        };
        let scheme = state
            .scheme
            .lock()
            .unwrap_or_else(|error| error.into_inner());

        let down = matches!(w_param, WM_KEYDOWN | WM_SYSKEYDOWN);
        let up = matches!(w_param, WM_KEYUP | WM_SYSKEYUP);
        if !down && !up {
            return CallNextHookEx(0, code, w_param, l_param);
        }
        if *state
            .capturing
            .lock()
            .unwrap_or_else(|error| error.into_inner())
        {
            // The UI is binding a key or editing: the key belongs to the
            // webview. Never swallow it here.
            return CallNextHookEx(0, code, w_param, l_param);
        }
        if !scheme.is_bound(&name) {
            return CallNextHookEx(0, code, w_param, l_param);
        }

        if down {
            let actions = scheme.actions_for(&name);
            let repeat = scheme.hold_interval(&name);
            drop(scheme);
            if actions.is_empty() && repeat.is_none() {
                return 1;
            }
            match repeat {
                Some(every) => {
                    let stop = Arc::new(Mutex::new(false));
                    state
                        .held
                        .lock()
                        .unwrap_or_else(|error| error.into_inner())
                        .insert(name.clone(), Arc::clone(&stop));
                    let _ = state.sender.send(Job::Repeat {
                        actions,
                        every,
                        stop,
                    });
                }
                None => {
                    let _ = state.sender.send(Job::Run(actions));
                }
            }
        } else {
            // Release: stop any repeat loop for this key.
            if let Some(stop) = state
                .held
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .remove(&name)
            {
                *stop.lock().unwrap_or_else(|error| error.into_inner()) = true;
            }
        }
        // Swallow the key so the emulator window never sees it twice.
        1
    }

    unsafe extern "system" fn mouse_proc(code: i32, w_param: usize, l_param: isize) -> isize {
        if code < 0 {
            return CallNextHookEx(0, code, w_param, l_param);
        }
        let state = state();
        let scheme = state
            .scheme
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if !scheme.capture_mouse {
            return CallNextHookEx(0, code, w_param, l_param);
        }
        let info = &*(l_param as *const MsLlHookStruct);
        match w_param {
            WM_MOUSEMOVE => {
                let aiming = state
                    .aiming
                    .lock()
                    .unwrap_or_else(|error| error.into_inner());
                if !*aiming {
                    return CallNextHookEx(0, code, w_param, l_param);
                }
                let Some(aim) = scheme.aim() else {
                    return CallNextHookEx(0, code, w_param, l_param);
                };
                let sensitivity = scheme.sensitivity;
                let aim_clone = aim.clone();
                let surface = scheme.surface;
                drop(scheme);

                // Coalesce motion: `adb input swipe` cannot run at pointer rate.
                let now = Instant::now();
                let mut last = state
                    .last_move
                    .lock()
                    .unwrap_or_else(|error| error.into_inner());
                if last.is_some_and(|previous| {
                    now.duration_since(previous) < Duration::from_millis(28)
                }) {
                    return 1;
                }
                *last = Some(now);
                drop(last);

                let mut pointer = state
                    .last_pointer
                    .lock()
                    .unwrap_or_else(|error| error.into_inner());
                let dx = (info.pt_x - pointer.0) as f32 / surface.width.max(1) as f32;
                let dy = (info.pt_y - pointer.1) as f32 / surface.height.max(1) as f32;
                *pointer = (info.pt_x, info.pt_y);
                drop(pointer);

                if dx.abs() < 0.0005 && dy.abs() < 0.0005 {
                    return 1;
                }
                let actions = aim_clone.actions(
                    surface,
                    Some((dx * sensitivity * 6.0, dy * sensitivity * 6.0)),
                );
                let _ = state.sender.send(Job::Run(actions));
                1
            }
            WM_RBUTTONDOWN => {
                let Some(aim) = scheme.aim() else {
                    return CallNextHookEx(0, code, w_param, l_param);
                };
                let centre = (aim.x, aim.y);
                drop(scheme);
                *state
                    .aiming
                    .lock()
                    .unwrap_or_else(|error| error.into_inner()) = true;
                let mut pointer = state
                    .last_pointer
                    .lock()
                    .unwrap_or_else(|error| error.into_inner());
                *pointer = (info.pt_x, info.pt_y);
                drop(pointer);
                let _ = centre;
                1
            }
            WM_RBUTTONUP => {
                drop(scheme);
                *state
                    .aiming
                    .lock()
                    .unwrap_or_else(|error| error.into_inner()) = false;
                1
            }
            WM_LBUTTONDOWN => {
                let Some(fire) = scheme.fire() else {
                    return CallNextHookEx(0, code, w_param, l_param);
                };
                let actions = fire.actions(scheme.surface, None);
                drop(scheme);
                let _ = state.sender.send(Job::Run(actions));
                1
            }
            WM_LBUTTONUP => 1,
            _ => CallNextHookEx(0, code, w_param, l_param),
        }
    }
}

#[cfg(not(windows))]
mod hook_thread {
    //! Non-Windows builds keep the API but capture nothing yet; the overlay
    //! still renders and adb injection still works from the UI.

    use super::*;

    pub fn hook_thread(
        _scheme: Arc<Mutex<CompiledScheme>>,
        _sender: Sender<Job>,
        running: Arc<Mutex<bool>>,
        _capturing: Arc<Mutex<bool>>,
    ) {
        while *running.lock().unwrap_or_else(|error| error.into_inner()) {
            std::thread::sleep(Duration::from_millis(250));
        }
    }
}

pub use hook_thread::hook_thread;

#[cfg(test)]
#[cfg(test)]
mod tests {
    use super::*;
    use easydroid_core::{FourKeys, KeyBinding, KeyKind, KeyMapConfig, KeyMapScheme};

    fn scheme_with(bindings: Vec<KeyBinding>) -> KeyMapConfig {
        KeyMapConfig {
            active: "test".into(),
            schemes: vec![KeyMapScheme {
                id: "test".into(),
                name: "test".into(),
                custom: true,
                bindings,
            }],
            ..KeyMapConfig::default()
        }
    }

    fn binding(kind: KeyKind, key: &str) -> KeyBinding {
        KeyBinding {
            id: format!("id-{key}"),
            key: key.into(),
            kind,
            ..KeyBinding::default()
        }
    }

    #[test]
    fn keys_are_matched_case_insensitively() {
        let config = scheme_with(vec![binding(KeyKind::Tap, "W")]);
        let compiled = CompiledScheme::from_config(&config, false, Surface::default());
        assert!(compiled.is_bound("w"));
        assert!(compiled.is_bound("W"));
        assert!(!compiled.is_bound("Q"));
    }

    #[test]
    fn tap_binding_produces_one_tap() {
        let config = scheme_with(vec![KeyBinding {
            x: 50.0,
            y: 25.0,
            ..binding(KeyKind::Tap, "Space")
        }]);
        let compiled = CompiledScheme::from_config(&config, false, Surface::default());
        let actions = compiled.actions_for("space");
        assert_eq!(actions.len(), 1);
        match &actions[0] {
            Action::Tap { x, y } => {
                assert!((x - 0.5).abs() < 0.001);
                assert!((y - 0.25).abs() < 0.001);
            }
            other => panic!("expected tap, got {other:?}"),
        }
    }

    #[test]
    fn repeat_binding_emits_the_configured_burst() {
        let config = scheme_with(vec![KeyBinding {
            count: 4,
            ..binding(KeyKind::Repeat, "R")
        }]);
        let compiled = CompiledScheme::from_config(&config, false, Surface::default());
        assert_eq!(compiled.actions_for("r").len(), 4);
    }

    #[test]
    fn dpad_registers_all_four_direction_keys() {
        let config = scheme_with(vec![KeyBinding {
            keys: FourKeys {
                up: "W".into(),
                down: "S".into(),
                left: "A".into(),
                right: "D".into(),
            },
            ..binding(KeyKind::Dpad, "W")
        }]);
        let compiled = CompiledScheme::from_config(&config, false, Surface::default());
        for key in ["w", "s", "a", "d"] {
            assert!(compiled.is_bound(key), "{key} should be bound");
        }
        // Up and down must not produce the same tap position.
        let up = compiled.actions_for("w");
        let down = compiled.actions_for("s");
        assert_ne!(format!("{up:?}"), format!("{down:?}"));
    }

    #[test]
    fn system_key_binding_emits_a_keyevent() {
        let config = scheme_with(vec![KeyBinding {
            keycode: "KEYCODE_BACK".into(),
            ..binding(KeyKind::SystemKey, "Escape")
        }]);
        let compiled = CompiledScheme::from_config(&config, false, Surface::default());
        match &compiled.actions_for("escape")[0] {
            Action::Key { keycode } => assert_eq!(keycode, "KEYCODE_BACK"),
            other => panic!("expected key event, got {other:?}"),
        }
    }

    #[test]
    fn hold_trigger_is_detected() {
        let config = scheme_with(vec![KeyBinding {
            trigger: TriggerMode::Hold,
            interval_ms: 80,
            ..binding(KeyKind::Tap, "F")
        }]);
        let compiled = CompiledScheme::from_config(&config, false, Surface::default());
        assert_eq!(compiled.hold_interval("f"), Some(Duration::from_millis(80)));
        assert!(compiled.hold_interval("q").is_none());
    }

    #[test]
    fn every_palette_kind_compiles_without_panicking() {
        // A scheme authored from the palette must never crash the hook thread,
        // even for kinds whose backend support is incomplete.
        let kinds = [
            KeyKind::Tap,
            KeyKind::Repeat,
            KeyKind::Swipe,
            KeyKind::Dpad,
            KeyKind::Aim,
            KeyKind::ViewMove,
            KeyKind::Fire,
            KeyKind::WalkRight,
            KeyKind::Cast,
            KeyKind::Gravity,
            KeyKind::Scroll,
            KeyKind::Zoom,
            KeyKind::Observe,
            KeyKind::LeftStick,
            KeyKind::RightStick,
            KeyKind::SystemKey,
        ];
        for kind in kinds {
            let config = scheme_with(vec![binding(kind, "K")]);
            let compiled = CompiledScheme::from_config(&config, true, Surface::default());
            let _ = compiled.actions_for("k");
        }
    }

    #[test]
    fn gravity_produces_no_action_instead_of_a_wrong_one() {
        let config = scheme_with(vec![binding(KeyKind::Gravity, "G")]);
        let compiled = CompiledScheme::from_config(&config, false, Surface::default());
        assert!(compiled.actions_for("g").is_empty());
    }

    #[test]
    fn aim_ignores_pointer_delta_when_none_is_supplied() {
        let config = scheme_with(vec![binding(KeyKind::Aim, "Mouse2")]);
        let compiled = CompiledScheme::from_config(&config, false, Surface::default());
        // Without a pointer delta there is nothing to move.
        assert!(compiled.actions_for("mouse2").is_empty());
    }
}

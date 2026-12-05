// SPDX-License-Identifier: GPL-2.0-or-later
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
            KeyKind::SystemKey => out.push(Action::Key {
                keycode: self.keycode.clone(),
            }),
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
                            keys.insert(binding.key.to_ascii_lowercase(), compiled);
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

    fn is_bound(&self, key: &str) -> bool {
        let key = key.to_ascii_lowercase();
        self.keys.contains_key(&key) || self.dpad.contains_key(&key)
    }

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
        std::thread::Builder::new()
            .name("easydroid-hotkeys".into())
            .spawn(move || hook_thread(scheme, sender, running))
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
    };
    result.is_ok()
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
    }

    static mut STATE: *mut HookState = std::ptr::null_mut();

    fn state() -> &'static HookState {
        unsafe { &*STATE }
    }

    pub fn hook_thread(
        scheme: Arc<Mutex<CompiledScheme>>,
        sender: Sender<Job>,
        running: Arc<Mutex<bool>>,
    ) {
        let state = Box::new(HookState {
            scheme,
            sender,
            held: Mutex::new(HashMap::new()),
            aiming: Mutex::new(false),
            last_move: Mutex::new(None),
            last_pointer: Mutex::new((0, 0)),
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

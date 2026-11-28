// SPDX-License-Identifier: GPL-2.0-or-later
// Copyright (c) 2026 EasyDroid contributors

//! The always-on-top key overlay window.
//!
//! The emulator lives in its own top-level window (scrcpy's, or QEMU's SDL
//! window when scrcpy is unavailable). We cannot paint into that window, so the
//! overlay is a separate, transparent window that is kept glued to the guest
//! window's client rectangle.
//!
//! The overlay is **display-only and fully click-through**: it is created with
//! `WS_EX_TRANSPARENT | WS_EX_LAYERED | WS_EX_NOACTIVATE`, so the mouse goes
//! straight through it to the emulator underneath. That is deliberate. All
//! input is captured by the global low-level hooks in [`crate::hotkeys`], which
//! see keys and mouse buttons no matter which window has focus — so there is
//! nothing for the overlay to receive, and a click-through layer cannot
//! accidentally swallow a click meant for the game.
//!
//! When the guest window moves or resizes, the host polls its rectangle on a
//! short timer and repositions the overlay. Polling is used instead of a
//! `SetWinEventHook` because the hook must run on a thread with a message
//! loop; a 120 ms poll is cheap and has no lifetime hazards.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};

/// Rectangle reported by the frontend for the emulator surface, in *screen*
/// pixels. The overlay window is placed exactly there.
#[derive(Debug, Clone, Copy, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SurfaceRect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl SurfaceRect {
    pub fn is_usable(&self) -> bool {
        self.width >= 80 && self.height >= 80
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OverlayState {
    pub visible: bool,
    pub message: String,
}

/// State of the floating key-mapping panel.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PanelState {
    pub visible: bool,
    pub message: String,
}

/// Shared, cheap-to-clone handle the Tauri commands use.
#[derive(Debug, Clone, Default)]
pub struct OverlayController {
    inner: Arc<OverlayInner>,
}

#[derive(Debug, Default)]
struct OverlayInner {
    visible: AtomicBool,
    rect: Mutex<Option<SurfaceRect>>,
}

impl OverlayController {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_visible(&self) -> bool {
        self.inner.visible.load(Ordering::Relaxed)
    }

    pub fn state(&self) -> OverlayState {
        OverlayState {
            visible: self.is_visible(),
            message: if self.is_visible() {
                "overlay visible".into()
            } else {
                "overlay hidden".into()
            },
        }
    }

    pub fn set_visible(&self, visible: bool) {
        self.inner.visible.store(visible, Ordering::Relaxed);
    }

    /// The rect currently tracked, used by the overlay page to lay out keys.
    #[allow(dead_code)]
    pub fn rect(&self) -> Option<SurfaceRect> {
        *self
            .inner
            .rect
            .lock()
            .unwrap_or_else(|error| error.into_inner())
    }

    pub fn set_rect(&self, rect: SurfaceRect) {
        let mut slot = self
            .inner
            .rect
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        *slot = rect.is_usable().then_some(rect);
    }

    pub fn clear(&self) {
        self.set_visible(false);
        let mut slot = self
            .inner
            .rect
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        *slot = None;
    }
}

/// How often the overlay is re-glued to the guest window.
pub const TRACK_INTERVAL: Duration = Duration::from_millis(120);

/// Place the overlay window exactly over the emulator surface and make it a
/// click-through, always-on-top layer.
pub fn place_window(window: &tauri::WebviewWindow, rect: SurfaceRect) {
    if !rect.is_usable() {
        return;
    }
    let _ = window.set_position(tauri::PhysicalPosition::new(rect.x, rect.y));
    let _ = window.set_size(tauri::PhysicalSize::new(
        rect.width.max(1) as u32,
        rect.height.max(1) as u32,
    ));
    let _ = window.set_always_on_top(true);
    #[cfg(windows)]
    {
        // Tauri's own window flags cannot express "click-through", so the
        // extended style is applied directly once the handle is available.
        if let Ok(raw) = window.hwnd() {
            platform::apply_overlay_style(raw.0 as platform::Hwnd);
            platform::move_topmost(raw.0 as platform::Hwnd, rect);
        }
    }
}

/// Place the floating key panel to the right of the device window, or inside
/// its right edge when the screen has no room. Falls back to a fixed position
/// when the device window is not tracked yet.
pub fn place_panel(window: &tauri::WebviewWindow, device: Option<SurfaceRect>) {
    const PANEL_WIDTH: i32 = 296;
    const PANEL_HEIGHT: i32 = 420;
    const MARGIN: i32 = 8;

    let (x, y) = match device {
        Some(rect) if rect.is_usable() => {
            let right = rect.x + rect.width + MARGIN;
            // Anchor to the top-right of the device frame, like MuMu does.
            (right, rect.y + MARGIN)
        }
        _ => (200, 200),
    };
    let _ = window.set_size(tauri::PhysicalSize::new(
        PANEL_WIDTH as u32,
        PANEL_HEIGHT as u32,
    ));
    let _ = window.set_position(tauri::PhysicalPosition::new(x, y));
    let _ = window.set_always_on_top(true);
}

/// Follow the emulator window: when it moves, resizes, is minimised or closes,
/// the overlay follows (or hides). Runs until the controller is cleared.
pub fn spawn_tracker(
    controller: OverlayController,
    pid: u32,
    window: Option<tauri::WebviewWindow>,
    panel: Option<tauri::WebviewWindow>,
) {
    std::thread::Builder::new()
        .name("easydroid-overlay-track".into())
        .spawn(move || {
            #[cfg(windows)]
            {
                let mut last: Option<SurfaceRect> = None;
                loop {
                    if !controller.is_visible() {
                        break;
                    }
                    let Some(hwnd) = platform::find_window_by_pid(pid) else {
                        // The window is gone (closed, minimised or the process
                        // exited): stop tracking and let the UI decide.
                        controller.clear();
                        if let Some(window) = window.as_ref() {
                            let _ = window.hide();
                        }
                        if let Some(panel) = panel.as_ref() {
                            let _ = panel.hide();
                        }
                        break;
                    };
                    let Some(rect) = platform::client_rect_on_screen(hwnd) else {
                        std::thread::sleep(TRACK_INTERVAL);
                        continue;
                    };
                    let changed = last.is_none_or(|previous| {
                        previous.x != rect.x
                            || previous.y != rect.y
                            || previous.width != rect.width
                            || previous.height != rect.height
                    });
                    if changed {
                        controller.set_rect(rect);
                        if let Some(window) = window.as_ref() {
                            place_window(window, rect);
                        }
                        // The panel rides along with the device frame.
                        if let Some(panel) = panel.as_ref() {
                            place_panel(panel, Some(rect));
                        }
                        last = Some(rect);
                    }
                    std::thread::sleep(TRACK_INTERVAL);
                }
            }
            #[cfg(not(windows))]
            {
                let _ = (controller, pid, window, panel);
            }
        })
        .ok();
}

#[cfg(windows)]
pub mod platform {
    //! Thin Win32 helpers. Every function is best-effort: a failure leaves the
    //! overlay where it is rather than breaking the session.

    use super::SurfaceRect;

    pub type Hwnd = isize;

    #[link(name = "user32")]
    extern "system" {
        pub fn GetWindowRect(hwnd: Hwnd, rect: *mut Rect) -> i32;
        pub fn GetClientRect(hwnd: Hwnd, rect: *mut Rect) -> i32;
        pub fn ClientToScreen(hwnd: Hwnd, point: *mut Point) -> i32;
        pub fn IsWindowVisible(hwnd: Hwnd) -> i32;
        pub fn IsIconic(hwnd: Hwnd) -> i32;
        pub fn GetWindowThreadProcessId(hwnd: Hwnd, pid: *mut u32) -> u32;
        pub fn FindWindowExW(
            parent: Hwnd,
            after: Hwnd,
            class: *const u16,
            title: *const u16,
        ) -> Hwnd;
        pub fn SetWindowPos(
            hwnd: Hwnd,
            insert_after: Hwnd,
            x: i32,
            y: i32,
            cx: i32,
            cy: i32,
            flags: u32,
        ) -> i32;
        pub fn SetLayeredWindowAttributes(hwnd: Hwnd, key: u32, alpha: u8, flags: u32) -> i32;
        pub fn GetWindowLongPtrW(hwnd: Hwnd, index: i32) -> isize;
        pub fn SetWindowLongPtrW(hwnd: Hwnd, index: i32, value: isize) -> isize;
    }

    #[repr(C)]
    #[derive(Default, Debug, Clone, Copy)]
    pub struct Rect {
        pub left: i32,
        pub top: i32,
        pub right: i32,
        pub bottom: i32,
    }

    #[repr(C)]
    #[derive(Default, Debug, Clone, Copy)]
    pub struct Point {
        pub x: i32,
        pub y: i32,
    }

    pub const HWND_TOPMOST: Hwnd = -1;
    pub const SWP_NOACTIVATE: u32 = 0x0010;
    pub const SWP_NOOWNERZORDER: u32 = 0x0200;
    pub const SWP_SHOWWINDOW: u32 = 0x0040;

    pub const GWL_EXSTYLE: i32 = -20;
    pub const WS_EX_LAYERED: isize = 0x0008_0000;
    /// Clicks pass straight through to the window below.
    pub const WS_EX_TRANSPARENT: isize = 0x0000_0020;
    pub const WS_EX_TOOLWINDOW: isize = 0x0000_0080;
    pub const WS_EX_NOACTIVATE: isize = 0x0800_0000;
    pub const LWA_ALPHA: u32 = 0x2;

    #[allow(dead_code)]
    pub fn wide(value: &str) -> Vec<u16> {
        value.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// Client area of `hwnd` in screen coordinates.
    pub fn client_rect_on_screen(hwnd: Hwnd) -> Option<SurfaceRect> {
        if hwnd == 0 {
            return None;
        }
        unsafe {
            if IsWindowVisible(hwnd) == 0 || IsIconic(hwnd) != 0 {
                return None;
            }
            let mut client = Rect::default();
            if GetClientRect(hwnd, &mut client) == 0 {
                return None;
            }
            let mut origin = Point::default();
            if ClientToScreen(hwnd, &mut origin) == 0 {
                return None;
            }
            let width = client.right - client.left;
            let height = client.bottom - client.top;
            (width > 0 && height > 0).then_some(SurfaceRect {
                x: origin.x,
                y: origin.y,
                width,
                height,
            })
        }
    }

    /// Find the first visible top-level window owned by `pid` that is large
    /// enough to be the emulator surface.
    pub fn find_window_by_pid(pid: u32) -> Option<Hwnd> {
        unsafe {
            let mut current: Hwnd = 0;
            loop {
                current = FindWindowExW(0, current, std::ptr::null(), std::ptr::null());
                if current == 0 {
                    return None;
                }
                let mut owner: u32 = 0;
                GetWindowThreadProcessId(current, &mut owner);
                if owner != pid {
                    continue;
                }
                if IsWindowVisible(current) == 0 || IsIconic(current) != 0 {
                    continue;
                }
                let mut rect = Rect::default();
                if GetWindowRect(current, &mut rect) == 0 {
                    continue;
                }
                if rect.right - rect.left >= 160 && rect.bottom - rect.top >= 160 {
                    return Some(current);
                }
            }
        }
    }

    /// Make a window layered, click-through, non-activating and topmost, then
    /// place it. `WS_EX_TRANSPARENT` is what makes the whole layer see-through
    /// for the mouse; the overlay never needs to receive input.
    pub fn apply_overlay_style(hwnd: Hwnd) {
        unsafe {
            let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            let next =
                style | WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, next);
            SetLayeredWindowAttributes(hwnd, 0, 255, LWA_ALPHA);
        }
    }

    pub fn move_topmost(hwnd: Hwnd, rect: SurfaceRect) {
        unsafe {
            SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                rect.x,
                rect.y,
                rect.width,
                rect.height,
                SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_SHOWWINDOW,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiny_rects_are_rejected() {
        assert!(!SurfaceRect {
            x: 0,
            y: 0,
            width: 10,
            height: 10
        }
        .is_usable());
        assert!(SurfaceRect {
            x: 0,
            y: 0,
            width: 640,
            height: 480
        }
        .is_usable());
    }

    #[test]
    fn controller_tracks_visibility_and_rect() {
        let controller = OverlayController::new();
        assert!(!controller.is_visible());
        controller.set_visible(true);
        assert!(controller.is_visible());
        controller.set_rect(SurfaceRect {
            x: 10,
            y: 20,
            width: 800,
            height: 600,
        });
        assert_eq!(controller.rect().map(|rect| rect.x), Some(10));
        controller.clear();
        assert!(!controller.is_visible());
        assert!(controller.rect().is_none());
    }

    #[test]
    fn unusable_rects_are_dropped() {
        let controller = OverlayController::new();
        controller.set_rect(SurfaceRect {
            x: 0,
            y: 0,
            width: 4,
            height: 4,
        });
        assert!(controller.rect().is_none());
    }
}

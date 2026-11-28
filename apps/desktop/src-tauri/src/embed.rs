// SPDX-License-Identifier: MIT
// Copyright (c) 2026 EasyDroid contributors

//! Embed the QEMU SDL window inside the EasyDroid main window.
//!
//! QEMU's SDL display always creates its own top-level window; there is no
//! option to hand it a parent handle. On Windows we can still embed it: once
//! the window exists we find it by process id, reparent it with `SetParent`
//! into a placeholder child window, and keep the child sized to the area the
//! UI reports. When embedding fails for any reason the emulator keeps running
//! in its own window, so this is strictly an enhancement.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::Serialize;

/// Placeholder window created inside the Tauri window that hosts QEMU.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EmbedState {
    pub embedded: bool,
    pub message: String,
}

#[derive(Debug, Default)]
pub struct Embedder {
    inner: Mutex<EmbedInner>,
}

#[derive(Debug, Default)]
struct EmbedInner {
    host: Option<isize>,
    guest: Option<isize>,
}

impl Embedder {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn state(&self) -> EmbedState {
        let inner = self.inner.lock().unwrap_or_else(|error| error.into_inner());
        EmbedState {
            embedded: inner.host.is_some() && inner.guest.is_some(),
            message: if inner.guest.is_some() {
                "embedded".into()
            } else {
                "not embedded".into()
            },
        }
    }

    /// Try to embed the QEMU window belonging to `pid` into the placeholder
    /// window with title `EASYDROID_EMBED_HOST`. Retries briefly because the
    /// SDL window appears a moment after QEMU starts.
    pub fn embed(&self, pid: u32, timeout: Duration) -> EmbedState {
        #[cfg(windows)]
        {
            if let Some(host) = find_host_window() {
                let deadline = Instant::now() + timeout;
                while Instant::now() < deadline {
                    if let Some(guest) = find_window_by_pid(pid) {
                        if attach(host, guest) {
                            let mut inner =
                                self.inner.lock().unwrap_or_else(|error| error.into_inner());
                            inner.host = Some(host);
                            inner.guest = Some(guest);
                            return self.state();
                        }
                    }
                    std::thread::sleep(Duration::from_millis(120));
                }
                return EmbedState {
                    embedded: false,
                    message: "QEMU window was not found in time".into(),
                };
            }
            return EmbedState {
                embedded: false,
                message: "embed host window is missing".into(),
            };
        }

        #[cfg(not(windows))]
        {
            let _ = pid;
            let _ = timeout;
            EmbedState {
                embedded: false,
                message: "window embedding is only implemented on Windows".into(),
            }
        }
    }

    /// Keep the guest window filling the host area.
    pub fn resize(&self, width: i32, height: i32) -> EmbedState {
        #[cfg(windows)]
        {
            let inner = self.inner.lock().unwrap_or_else(|error| error.into_inner());
            if let (Some(host), Some(guest)) = (inner.host, inner.guest) {
                move_resize(host, guest, width, height);
            }
        }
        #[cfg(not(windows))]
        {
            let _ = (width, height);
        }
        self.state()
    }

    /// Detach QEMU back into its own top-level window.
    pub fn release(&self) -> EmbedState {
        #[cfg(windows)]
        {
            let mut inner = self.inner.lock().unwrap_or_else(|error| error.into_inner());
            if let Some(guest) = inner.guest.take() {
                detach(guest);
            }
            inner.host = None;
        }
        self.state()
    }
}

#[cfg(windows)]
mod win {
    use std::ffi::c_void;

    pub type Hwnd = isize;

    #[link(name = "user32")]
    extern "system" {
        pub fn FindWindowW(class: *const u16, title: *const u16) -> Hwnd;
        pub fn FindWindowExW(
            parent: Hwnd,
            after: Hwnd,
            class: *const u16,
            title: *const u16,
        ) -> Hwnd;
        pub fn GetWindowThreadProcessId(hwnd: Hwnd, pid: *mut u32) -> u32;
        pub fn SetParent(hwnd: Hwnd, parent: Hwnd) -> Hwnd;
        pub fn MoveWindow(hwnd: Hwnd, x: i32, y: i32, w: i32, h: i32, repaint: i32) -> i32;
        pub fn GetClientRect(hwnd: Hwnd, rect: *mut Rect) -> i32;
        pub fn SetWindowLongPtrW(hwnd: Hwnd, index: i32, value: isize) -> isize;
        pub fn GetWindowLongPtrW(hwnd: Hwnd, index: i32) -> isize;
        pub fn ShowWindow(hwnd: Hwnd, cmd: i32) -> i32;
    }

    #[repr(C)]
    #[derive(Default)]
    pub struct Rect {
        pub left: i32,
        pub top: i32,
        pub right: i32,
        pub bottom: i32,
    }

    pub const GWL_STYLE: i32 = -16;
    pub const WS_CHILD: isize = 0x4000_0000;
    pub const WS_POPUP: isize = 0x8000_0000;
    pub const WS_CAPTION: isize = 0x00C0_0000;
    pub const WS_THICKFRAME: isize = 0x0004_0000;
    pub const SW_SHOW: i32 = 5;

    pub fn wide(value: &str) -> Vec<u16> {
        value.encode_utf16().chain(std::iter::once(0)).collect()
    }

    pub fn _unused(_: *const c_void) {}
}

/// The EasyDroid main window is the host: QEMU becomes a child of it and is
/// positioned over the emulator surface by `resize`.
#[cfg(windows)]
fn find_host_window() -> Option<isize> {
    let handle = unsafe { win::FindWindowW(std::ptr::null(), win::wide("EasyDroid").as_ptr()) };
    (handle != 0).then_some(handle)
}

#[cfg(windows)]
fn find_window_by_pid(pid: u32) -> Option<isize> {
    // Enumerate top-level windows and keep the first one owned by QEMU that is
    // visible and large enough to be the display surface.
    let mut found = None;
    unsafe {
        let mut current: isize = 0;
        loop {
            current = win::FindWindowExW(0, current, std::ptr::null(), std::ptr::null());
            if current == 0 {
                break;
            }
            let mut owner: u32 = 0;
            win::GetWindowThreadProcessId(current, &mut owner);
            if owner == pid {
                let mut rect = win::Rect::default();
                if win::GetClientRect(current, &mut rect) == 1 {
                    let width = rect.right - rect.left;
                    let height = rect.bottom - rect.top;
                    if width >= 64 && height >= 64 {
                        found = Some(current);
                        break;
                    }
                }
            }
        }
    }
    found
}

#[cfg(windows)]
fn attach(host: isize, guest: isize) -> bool {
    unsafe {
        let style = win::GetWindowLongPtrW(guest, win::GWL_STYLE);
        let child_style =
            (style & !(win::WS_POPUP | win::WS_CAPTION | win::WS_THICKFRAME)) | win::WS_CHILD;
        win::SetWindowLongPtrW(guest, win::GWL_STYLE, child_style);
        if win::SetParent(guest, host) == 0 && win::GetWindowLongPtrW(guest, win::GWL_STYLE) == 0 {
            return false;
        }
        win::ShowWindow(guest, win::SW_SHOW);
        true
    }
}

#[cfg(windows)]
fn move_resize(host: isize, guest: isize, width: i32, height: i32) {
    let mut rect = win::Rect::default();
    unsafe {
        if win::GetClientRect(host, &mut rect) == 1 {
            let w = if width > 0 {
                width
            } else {
                rect.right - rect.left
            };
            let h = if height > 0 {
                height
            } else {
                rect.bottom - rect.top
            };
            win::MoveWindow(guest, 0, 0, w, h, 1);
        }
    }
}

#[cfg(windows)]
fn detach(guest: isize) {
    unsafe {
        win::SetParent(guest, 0);
        let style = win::GetWindowLongPtrW(guest, win::GWL_STYLE);
        win::SetWindowLongPtrW(
            guest,
            win::GWL_STYLE,
            (style & !win::WS_CHILD) | win::WS_CAPTION | win::WS_THICKFRAME,
        );
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 EasyDroid contributors

//! Embed the emulator's native window inside the EasyDroid window.
//!
//! crosvm owns its display: it creates one Win32 window per scanout and paints
//! the guest framebuffer into it. Rather than reimplementing that pipeline, this
//! module re-parents the crosvm window into our own window with `SetParent`, so
//! the device appears as a pane of the app instead of a separate top-level
//! window the user has to arrange.
//!
//! The implementation talks to user32/kernel32 directly instead of pulling in a
//! binding crate: the five calls involved are stable ABI and adding a dependency
//! for them would be more risk than value.
//!
//! Detaching is important on shutdown - a child window outlives its parent's
//! message loop in confusing ways, so `detach` re-parents back to the desktop
//! before the emulator is stopped.

use serde::Serialize;

/// Outcome of an attach attempt, for the UI to react to.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EmbedResult {
    /// True when the emulator window is now a child of the app window.
    pub attached: bool,
    /// Size of the embedded client area, in physical pixels.
    pub width: u32,
    pub height: u32,
}

#[cfg(windows)]
mod imp {
    use super::EmbedResult;
    use std::ffi::c_void;

    type Hwnd = isize;
    type Bool = i32;

    #[repr(C)]
    #[derive(Default, Clone, Copy)]
    struct Rect {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }

    #[link(name = "user32")]
    extern "system" {
        fn EnumWindows(cb: extern "system" fn(Hwnd, isize) -> Bool, lparam: isize) -> Bool;
        fn GetWindowThreadProcessId(hwnd: Hwnd, pid: *mut u32) -> u32;
        fn IsWindowVisible(hwnd: Hwnd) -> Bool;
        fn GetClientRect(hwnd: Hwnd, rect: *mut Rect) -> Bool;
        fn GetWindowRect(hwnd: Hwnd, rect: *mut Rect) -> Bool;
        fn SetParent(child: Hwnd, parent: Hwnd) -> Hwnd;
        fn MoveWindow(hwnd: Hwnd, x: i32, y: i32, w: i32, h: i32, repaint: Bool) -> Bool;
        fn ShowWindow(hwnd: Hwnd, cmd: i32) -> Bool;
        fn GetWindowLongW(hwnd: Hwnd, index: i32) -> i32;
        fn SetWindowLongW(hwnd: Hwnd, index: i32, value: i32) -> i32;
        fn GetDesktopWindow() -> Hwnd;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn OpenProcess(access: u32, inherit: Bool, pid: u32) -> *mut c_void;
        fn CloseHandle(handle: *mut c_void) -> Bool;
        fn QueryFullProcessImageNameW(
            process: *mut c_void,
            flags: u32,
            buffer: *mut u16,
            size: *mut u32,
        ) -> Bool;
    }

    const GWL_STYLE: i32 = -16;
    const WS_CHILD: i32 = 0x4000_0000;
    const WS_POPUP: i32 = 0x8000_0000u32 as i32;
    const SW_SHOW: i32 = 5;
    const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;

    /// Is this pid's executable named like the emulator?
    fn is_emulator_process(pid: u32) -> bool {
        unsafe {
            let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if handle.is_null() {
                return false;
            }
            let mut buf = [0u16; 512];
            let mut len = buf.len() as u32;
            let ok = QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut len);
            CloseHandle(handle);
            if ok == 0 {
                return false;
            }
            let path = String::from_utf16_lossy(&buf[..len as usize]);
            let name = path.rsplit(['\\', '/']).next().unwrap_or("").to_ascii_lowercase();
            name.starts_with("crosvm")
        }
    }

    struct FindCtx {
        best: Hwnd,
        best_area: i64,
    }

    extern "system" fn enum_cb(hwnd: Hwnd, lparam: isize) -> Bool {
        let ctx = unsafe { &mut *(lparam as *mut FindCtx) };
        let mut pid = 0u32;
        unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
        if pid == 0 || !is_emulator_process(pid) {
            return 1; // continue
        }
        if unsafe { IsWindowVisible(hwnd) } == 0 {
            return 1;
        }
        let mut rect = Rect::default();
        if unsafe { GetWindowRect(hwnd, &mut rect) } == 0 {
            return 1;
        }
        let area = (rect.right - rect.left) as i64 * (rect.bottom - rect.top) as i64;
        // The scanout that actually shows the guest is the largest one; the
        // others are 1x1 placeholders crosvm creates up front.
        if area > ctx.best_area {
            ctx.best = hwnd;
            ctx.best_area = area;
        }
        1
    }

    /// Locate the largest visible crosvm window.
    fn find_emulator_window() -> Option<Hwnd> {
        let mut ctx = FindCtx {
            best: 0,
            best_area: 0,
        };
        unsafe { EnumWindows(enum_cb, &mut ctx as *mut FindCtx as isize) };
        if ctx.best == 0 {
            None
        } else {
            Some(ctx.best)
        }
    }

    /// Re-parent the emulator window into `parent` and size it to fit.
    pub fn attach(parent: Hwnd) -> Result<EmbedResult, String> {
        if parent == 0 {
            return Err("the app window has no native handle yet".to_string());
        }
        let child = find_emulator_window()
            .ok_or_else(|| "no emulator window found; start the emulator first".to_string())?;

        // A WS_POPUP window cannot be a child; clear it and set WS_CHILD, then
        // let the frame change take effect.
        unsafe {
            let style = GetWindowLongW(child, GWL_STYLE);
            let new_style = (style & !WS_POPUP) | WS_CHILD;
            SetWindowLongW(child, GWL_STYLE, new_style);
            SetParent(child, parent);
        }

        let mut rect = Rect::default();
        if unsafe { GetClientRect(parent, &mut rect) } == 0 {
            return Err("failed to measure the app window".to_string());
        }
        let width = (rect.right - rect.left).max(1);
        let height = (rect.bottom - rect.top).max(1);
        unsafe {
            MoveWindow(child, 0, 0, width, height, 1);
            ShowWindow(child, SW_SHOW);
        }
        Ok(EmbedResult {
            attached: true,
            width: width as u32,
            height: height as u32,
        })
    }

    /// Send the emulator window back to the desktop.
    pub fn detach() -> Result<(), String> {
        let Some(child) = find_emulator_window() else {
            return Ok(());
        };
        unsafe {
            let desktop = GetDesktopWindow();
            SetParent(child, desktop);
            let style = GetWindowLongW(child, GWL_STYLE);
            SetWindowLongW(child, GWL_STYLE, (style & !WS_CHILD) | WS_POPUP);
        }
        Ok(())
    }

    /// Resize the embedded window, e.g. after the app window changes size.
    pub fn resize(parent: Hwnd) -> Result<EmbedResult, String> {
        attach(parent)
    }
}

#[cfg(not(windows))]
mod imp {
    use super::EmbedResult;

    pub fn attach(_parent: isize) -> Result<EmbedResult, String> {
        Err("window embedding is Windows-only".to_string())
    }
    pub fn detach() -> Result<(), String> {
        Ok(())
    }
    pub fn resize(_parent: isize) -> Result<EmbedResult, String> {
        Err("window embedding is Windows-only".to_string())
    }
}

/// Attach the emulator window into the given app window handle.
pub fn attach(parent: isize) -> Result<EmbedResult, String> {
    imp::attach(parent)
}

/// Detach the emulator window back to the desktop.
pub fn detach() -> Result<(), String> {
    imp::detach()
}

/// Re-fit the embedded window to the app window's client area.
pub fn resize(parent: isize) -> Result<EmbedResult, String> {
    imp::resize(parent)
}

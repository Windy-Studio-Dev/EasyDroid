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
//! binding crate: the calls involved are stable ABI and adding a dependency for
//! them would be more risk than value.
//!
//! Once reparented the window is no longer returned by `EnumWindows`, so the
//! embedded child handle is retained in a process-global atomic and reused for
//! resize/detach. Detaching restores the original window style and re-parents
//! back to the desktop.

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
    use std::sync::atomic::{AtomicIsize, AtomicU32, Ordering};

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
        fn GetClassNameW(hwnd: Hwnd, buf: *mut u16, len: i32) -> i32;
        fn GetClientRect(hwnd: Hwnd, rect: *mut Rect) -> Bool;
        fn GetWindowRect(hwnd: Hwnd, rect: *mut Rect) -> Bool;
        fn SetParent(child: Hwnd, parent: Hwnd) -> Hwnd;
        fn MoveWindow(hwnd: Hwnd, x: i32, y: i32, w: i32, h: i32, repaint: Bool) -> Bool;
        fn ShowWindow(hwnd: Hwnd, cmd: i32) -> Bool;
        fn SetWindowPos(
            hwnd: Hwnd,
            after: Hwnd,
            x: i32,
            y: i32,
            cx: i32,
            cy: i32,
            flags: u32,
        ) -> Bool;
        fn GetWindowLongW(hwnd: Hwnd, index: i32) -> i32;
        fn SetWindowLongW(hwnd: Hwnd, index: i32, value: i32) -> i32;
        fn GetDesktopWindow() -> Hwnd;
        fn GetAncestor(hwnd: Hwnd, flags: u32) -> Hwnd;
        fn IsWindow(hwnd: Hwnd) -> Bool;
        fn SetForegroundWindow(hwnd: Hwnd) -> Bool;
    }

    #[link(name = "user32")]
    extern "system" {
        fn SetFocus(hwnd: Hwnd) -> Hwnd;
        fn GetFocus() -> Hwnd;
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
    const GWL_EXSTYLE: i32 = -20;
    const WS_EX_APPWINDOW: u32 = 0x0004_0000;
    const SWP_FRAMECHANGED: u32 = 0x0020;
    const SWP_SHOWWINDOW: u32 = 0x0040;
    const WS_CHILD: i32 = 0x4000_0000;
    const WS_POPUP: i32 = 0x8000_0000u32 as i32;
    const WS_CAPTION: i32 = 0x00C0_0000;
    const WS_THICKFRAME: i32 = 0x0004_0000;
    const WS_SYSMENU: i32 = 0x0008_0000;
    const WS_MINIMIZEBOX: i32 = 0x0002_0000;
    const WS_MAXIMIZEBOX: i32 = 0x0001_0000;
    /// Only meaningful on a WS_CHILD window; harmless on a top-level one.
    const WS_TABSTOP: i32 = 0x0001_0000;
    const GA_PARENT: u32 = 1;
    const SW_SHOW: i32 = 5;
    const SW_HIDE: i32 = 0;
    const HWND_TOP: Hwnd = 0;
    const SWP_NOSIZE: u32 = 0x0001;
    const SWP_NOMOVE: u32 = 0x0002;
    const SWP_NOACTIVATE: u32 = 0x0010;
    const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;

    /// The crosvm window currently reparented into the app, or 0.
    static EMBEDDED_CHILD: AtomicIsize = AtomicIsize::new(0);
    /// Process id of the embedded crosvm window; 0 when unknown/none.
    static EMBEDDED_CHILD_PID: AtomicU32 = AtomicU32::new(0);
    /// The window style before we turned it into a child, restored on detach.
    static ORIGINAL_STYLE: AtomicIsize = AtomicIsize::new(0);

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

    fn window_class(hwnd: Hwnd) -> String {
        let mut buf = [0u16; 64];
        let len = unsafe { GetClassNameW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
        if len <= 0 {
            String::new()
        } else {
            String::from_utf16_lossy(&buf[..len as usize])
        }
    }

    struct FindCtx {
        best: Hwnd,
        best_area: i64,
        target_pid: u32,
    }

    extern "system" fn enum_cb(hwnd: Hwnd, lparam: isize) -> Bool {
        let ctx = unsafe { &mut *(lparam as *mut FindCtx) };
        let mut pid = 0u32;
        unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
        if ctx.target_pid != 0 && pid != ctx.target_pid {
            return 1; // another instance's window
        }
        if pid == 0 || !is_emulator_process(pid) {
            return 1; // continue
        }
        if !window_class(hwnd).starts_with("CROSVM") {
            return 1;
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
        // others are hidden placeholders crosvm creates up front.
        if area > ctx.best_area {
            ctx.best = hwnd;
            ctx.best_area = area;
        }
        1
    }

    /// Locate the largest visible crosvm window (`CROSVM_*` class).
    fn find_emulator_window(target_pid: Option<u32>) -> Option<Hwnd> {
        let mut ctx = FindCtx {
            best: 0,
            best_area: 0,
            target_pid: target_pid.unwrap_or(0),
        };
        unsafe { EnumWindows(enum_cb, &mut ctx as *mut FindCtx as isize) };
        if ctx.best == 0 {
            None
        } else {
            Some(ctx.best)
        }
    }

    fn fit_child(parent: Hwnd, child: Hwnd, top: i32) -> Result<EmbedResult, String> {
        let mut rect = Rect::default();
        if unsafe { GetClientRect(parent, &mut rect) } == 0 {
            return Err("failed to measure the app window".to_string());
        }
        let width = (rect.right - rect.left).max(1);
        let height = (rect.bottom - rect.top).max(1);
        let top = top.clamp(0, height.saturating_sub(1));
        let child_height = (height - top).max(1);
        unsafe {
            MoveWindow(child, 0, top, width, child_height, 1);
            ShowWindow(child, SW_SHOW);
        }
        Ok(EmbedResult {
            attached: true,
            width: width as u32,
            height: child_height as u32,
        })
    }

    /// Re-parent the emulator window into `parent`, leaving `top` physical
    /// pixels for the app's toolbar.
    pub fn attach(parent: Hwnd, top: i32) -> Result<EmbedResult, String> {
        attach_pid(parent, top, None)
    }

    /// Attach the crosvm window belonging to `target_pid`, so multiple
    /// instances can be embedded one at a time without picking the wrong
    /// window. Passing None preserves the old "largest visible window" rule.
    pub fn attach_pid(
        parent: Hwnd,
        top: i32,
        target_pid: Option<u32>,
    ) -> Result<EmbedResult, String> {
        if parent == 0 {
            return Err("the app window has no native handle yet".to_string());
        }

        let cached = EMBEDDED_CHILD.load(Ordering::SeqCst);
        let cached_pid = EMBEDDED_CHILD_PID.load(Ordering::SeqCst);
        let wanted_pid = target_pid.unwrap_or(0);
        // Switching instances: detach the previously embedded child first.
        if cached != 0 && wanted_pid != 0 && cached_pid != 0 && cached_pid != wanted_pid {
            let _ = detach();
        }
        let cached = EMBEDDED_CHILD.load(Ordering::SeqCst);
        let child = if cached != 0 {
            cached
        } else {
            let found = find_emulator_window(target_pid)
                .ok_or_else(|| "no emulator window found; start the emulator first".to_string())?;
            let style = unsafe { GetWindowLongW(found, GWL_STYLE) };
            ORIGINAL_STYLE.store(style as isize, Ordering::SeqCst);
            // A WS_POPUP/top-level window cannot be a child cleanly. Remove the
            // caption/thick frame so the guest pane has no stray title bar, and
            // mark it as WS_CHILD before reparenting.
            let child_style = (style
                & !(WS_POPUP
                    | WS_CAPTION
                    | WS_THICKFRAME
                    | WS_SYSMENU
                    | WS_MINIMIZEBOX
                    | WS_MAXIMIZEBOX))
                | WS_CHILD;
            unsafe {
                SetWindowLongW(found, GWL_STYLE, child_style);
                SetParent(found, parent);
            }
            EMBEDDED_CHILD.store(found, Ordering::SeqCst);
            let mut child_pid = 0u32;
            unsafe { GetWindowThreadProcessId(found, &mut child_pid) };
            EMBEDDED_CHILD_PID.store(child_pid, Ordering::SeqCst);
            found
        };

        // Keep the child associated with the current parent even when the app
        // window was recreated.
        unsafe { SetParent(child, parent) };
        fit_child(parent, child, top)
    }

    /// Send the emulator window back to the desktop.
    pub fn detach() -> Result<(), String> {
        let child = EMBEDDED_CHILD.swap(0, Ordering::SeqCst);
        EMBEDDED_CHILD_PID.store(0, Ordering::SeqCst);
        let child = if child != 0 {
            child
        } else {
            match find_emulator_window(None) {
                Some(found) => found,
                None => return Ok(()),
            }
        };
        let original_style = ORIGINAL_STYLE.swap(0, Ordering::SeqCst);
        unsafe {
            // Remember the pane position on screen: child coordinates are
            // parent-relative, but GetWindowRect already returns screen pixels.
            let mut rect = Rect::default();
            if GetWindowRect(child, &mut rect) == 0 || rect.right - rect.left < 320 || rect.bottom - rect.top < 240 {
                rect = Rect { left: 120, top: 80, right: 120 + 1180, bottom: 80 + 780 };
            }
            // Restore a real top-level window: drop WS_CHILD first, then
            // SetParent(NULL). (The old code reparented to GetDesktopWindow(),
            // which left the window a child of the desktop: it could not be
            // moved, minimised or made an ordinary window again.)
            let style = if original_style != 0 {
                original_style as i32
            } else {
                (GetWindowLongW(child, GWL_STYLE) & !WS_CHILD)
                    | WS_POPUP
                    | WS_CAPTION
                    | WS_THICKFRAME
                    | WS_SYSMENU
                    | WS_MINIMIZEBOX
                    | WS_MAXIMIZEBOX
            };
            SetWindowLongW(child, GWL_STYLE, style);
            SetParent(child, 0);
            // Give it a taskbar button again and re-apply the frame geometry.
            let ex = GetWindowLongW(child, GWL_EXSTYLE) as u32 | WS_EX_APPWINDOW;
            SetWindowLongW(child, GWL_EXSTYLE, ex as i32);
            let width = (rect.right - rect.left).max(640);
            let height = (rect.bottom - rect.top).max(480);
            SetWindowPos(
                child,
                HWND_TOP,
                rect.left,
                rect.top,
                width,
                height,
                SWP_FRAMECHANGED | SWP_SHOWWINDOW,
            );
            ShowWindow(child, SW_SHOW);
            SetForegroundWindow(child);
        }
        Ok(())
    }

    /// Resize the embedded window, e.g. after the app window changes size.
    pub fn resize(parent: Hwnd, top: i32) -> Result<EmbedResult, String> {
        let child = EMBEDDED_CHILD.load(Ordering::SeqCst);
        if child == 0 {
            return attach(parent, top);
        }
        fit_child(parent, child, top)
    }

    pub fn is_embedded() -> bool {
        EMBEDDED_CHILD.load(Ordering::SeqCst) != 0
    }

    /// Hide or show the embedded child window without detaching it.
    ///
    /// The app keeps the crosvm pane hidden while Android boots and shows a
    /// progress screen in the webview; the pane is revealed once the guest
    /// boot script reports the launcher is ready.
    pub fn set_visible(visible: bool) -> Result<(), String> {
        let child = EMBEDDED_CHILD.load(Ordering::SeqCst);
        if child == 0 {
            return Ok(());
        }
        unsafe {
            ShowWindow(child, if visible { SW_SHOW } else { SW_HIDE });
            if visible {
                // Put the guest pane above the WebView2 child window; otherwise
                // it stays behind the page and the screen looks blank.
                SetWindowPos(
                    child,
                    HWND_TOP,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                );
            }
        }
        Ok(())
    }

    /// Leave a short burst of keyboard input for the guest pane: make the
    /// reparented crosvm window the focus of its (webview) parent. Windows
    /// delivers WM_KEYDOWN to the focused child, so after this every host key
    /// that is not a bound hotkey reaches crosvm's window_keyboard device
    /// directly (host-key combos, IME-free letters, Enter in text fields).
    ///
    /// Returns true when the guest pane currently owns the focus. The caller
    /// pairs it with [`guest_keyboard`] = false once the burst ends (binding
    /// editor opened, app behind deactivated).
    pub fn focus_guest(active: bool) -> bool {
        let child = EMBEDDED_CHILD.load(Ordering::SeqCst);
        if child == 0 {
            // Not embedded: the guest is its own top-level window and gets the
            // keyboard when the user clicks it; nothing to do here.
            return false;
        }
        if unsafe { IsWindow(child) } == 0 {
            // The VM exited or detached: forget the stale handle.
            EMBEDDED_CHILD.store(0, Ordering::SeqCst);
            EMBEDDED_CHILD_PID.store(0, Ordering::SeqCst);
            return false;
        }
        let parent = unsafe { GetAncestor(child, GA_PARENT) };
        if parent == 0 {
            return false;
        }
        if active {
            // Make the guest pane part of the parent's Tab order, then focus
            // it. `SetFocus` moves focus within the owning thread's attached
            // queue; it never activates the app from the background.
            unsafe {
                let style = GetWindowLongW(child, GWL_STYLE) as u32 | WS_TABSTOP as u32;
                SetWindowLongW(child, GWL_STYLE, style as i32);
            }
            focus_hwnd(child)
        } else {
            // Hand the focus back to the webview that hosts the pane so the
            // binding editor and Escape-to-finish work again.
            focus_hwnd(parent);
            false
        }
    }

    /// `SetFocus` works on the calling thread's attached input queue, which
    /// is the one WebView2 commands run on when called from the page.
    fn focus_hwnd(hwnd: Hwnd) -> bool {
        unsafe {
            SetFocus(hwnd);
            GetFocus() == hwnd
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use super::EmbedResult;

    pub fn attach(_parent: isize, _top: i32) -> Result<EmbedResult, String> {
        Err("window embedding is Windows-only".to_string())
    }

    pub fn attach_pid(
        _parent: isize,
        _top: i32,
        _target_pid: Option<u32>,
    ) -> Result<EmbedResult, String> {
        Err("window embedding is Windows-only".to_string())
    }
    pub fn detach() -> Result<(), String> {
        Ok(())
    }
    pub fn resize(_parent: isize, _top: i32) -> Result<EmbedResult, String> {
        Err("window embedding is Windows-only".to_string())
    }
    pub fn is_embedded() -> bool {
        false
    }
    pub fn set_visible(_visible: bool) -> Result<(), String> {
        Ok(())
    }

    pub fn focus_guest(_active: bool) -> bool {
        false
    }
}

/// Attach the emulator window into the given app window handle, reserving
/// `top` physical pixels for a toolbar.
pub fn attach(parent: isize, top: i32) -> Result<EmbedResult, String> {
    imp::attach(parent, top)
}

/// PID-aware variant used by multi-instance embedding.
pub fn attach_pid(
    parent: isize,
    top: i32,
    target_pid: Option<u32>,
) -> Result<EmbedResult, String> {
    imp::attach_pid(parent, top, target_pid)
}

/// Detach the emulator window back to the desktop.
pub fn detach() -> Result<(), String> {
    imp::detach()
}

/// Re-fit the embedded window below the toolbar.
pub fn resize(parent: isize, top: i32) -> Result<EmbedResult, String> {
    imp::resize(parent, top)
}

/// Whether an emulator window is currently embedded.
pub fn is_embedded() -> bool {
    imp::is_embedded()
}

/// Show or hide the embedded emulator window without detaching it.
pub fn set_visible(visible: bool) -> Result<(), String> {
    imp::set_visible(visible)
}

/// Give the embedded guest pane the keyboard focus (`active`) or hand it back
/// to the webview. Returns whether the pane now owns the focus.
pub fn focus_guest(active: bool) -> bool {
    imp::focus_guest(active)
}

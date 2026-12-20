// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 EasyDroid contributors

// EasyDroid: always use the GUI subsystem on Windows, including debug builds.
// Otherwise launching the app from a desktop shortcut flashes a console window
// even though every child process already uses CREATE_NO_WINDOW.
#![cfg_attr(windows, windows_subsystem = "windows")]

fn main() {
    easydroid_desktop_lib::run();
}

// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 EasyDroid contributors

//! Tauri entry point. State is created in `setup` so a broken configuration or
//! unwritable data directory fails with a real error instead of panicking
//! inside the window.
//!
//! The app owns three windows, mirroring how MuMu organises the emulator:
//!
//! - `main`: the management UI (devices, plugins, settings). It is *not* where
//!   key mapping is edited.
//! - `keyoverlay`: a frameless, transparent, always-on-top layer glued to the
//!   emulator's own window. It draws the key hints and, in edit mode, takes the
//!   mouse so controls can be dragged.
//! - `keypanel`: the small floating panel anchored to the device frame — scheme
//!   list, hint visibility, opacity, sensitivity and the editor entry point.
//!
//! The emulator itself never runs inside any of them: QEMU's SDL backend opens
//! a separate top-level window, which is what the other two windows track.

mod commands;
mod hotkeys;
mod overlay;
mod state;
mod virtualization;
mod keymap_presets;
mod crosvm_input;
mod app_windows;
mod update;
mod emulator_window;

use tauri::{Manager, WebviewUrl, WebviewWindowBuilder};

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let state = state::AppState::initialize()
                .map_err(|error| -> Box<dyn std::error::Error> { Box::new(error) })?;
            let _ = app.manage(state);

            // Both auxiliary windows are created up front but stay hidden until
            // a display window exists; creating them lazily would add a visible
            // delay to every start.
            if app.get_webview_window("keyoverlay").is_none() {
                let overlay = WebviewWindowBuilder::new(
                    app,
                    "keyoverlay",
                    WebviewUrl::App("overlay.html".into()),
                )
                .title("EasyDroid 按键浮层")
                .decorations(false)
                .transparent(true)
                .always_on_top(true)
                .skip_taskbar(true)
                .resizable(false)
                .focused(false)
                .visible(false)
                .shadow(false)
                .build();
                if let Err(error) = overlay {
                    eprintln!("could not create the key overlay window: {error}");
                }
            }

            if app.get_webview_window("keypanel").is_none() {
                let panel = WebviewWindowBuilder::new(
                    app,
                    "keypanel",
                    WebviewUrl::App("panel.html".into()),
                )
                .title("EasyDroid 按键方案")
                .inner_size(296.0, 420.0)
                .resizable(false)
                .always_on_top(true)
                .skip_taskbar(true)
                .visible(false)
                .build();
                if let Err(error) = panel {
                    eprintln!("could not create the key panel window: {error}");
                }
            }

            // The emulator window is created here (like the panel/overlay above)
            // and stays hidden until the user starts the emulator. Creating it
            // lazily from the open_emulator_window command left its webview on
            // about:blank in the Tauri 2.12 build; a window created in setup
            // loads its page normally (the panel/overlay prove it).
            if app.get_webview_window("emulator").is_none() {
                let emulator = WebviewWindowBuilder::new(
                    app,
                    "emulator",
                    WebviewUrl::App("emulator.html".into()),
                )
                .title("EasyDroid 模拟器")
                .inner_size(1180.0, 800.0)
                .min_inner_size(720.0, 560.0)
                .visible(false)
                .build();
                if let Err(error) = emulator {
                    eprintln!("could not create the emulator window: {error}");
                }
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::app_info,
            commands::save_config,
            commands::start_emulator,
            commands::stop_emulator,
            commands::start_emulator_instance,
            commands::stop_emulator_instance,
            commands::select_emulator_instance,
            commands::list_emulator_instances,
            commands::emulator_status,
            commands::tail_log,
            commands::list_plugins,
            commands::install_plugin,
            commands::set_plugin_enabled,
            commands::plugin_session,
            commands::plugin_call,
            commands::refresh_environment,
            commands::check_virtualization,
            commands::enable_virtualization,
            commands::restart_computer,
            commands::check_for_update,
            commands::open_url,
            commands::attach_emulator_window,
            commands::embed_emulator_window,
            commands::set_emulator_visible,
            commands::boot_progress,
            commands::resize_emulator_window,
            commands::emulator_embedded_state,
            commands::detach_emulator_window,
            commands::list_keymap_presets,
            commands::memory_presets,
            commands::memory_limits,
            commands::storage_info,
            commands::list_launchable_apps,
            commands::launch_app_window,
            commands::analyze_report,
            commands::install_translation_layer,
            commands::install_system_images,
            commands::inject_key,
            commands::guest_key,
            commands::set_key_capture,
            commands::guest_keyboard,
            commands::is_key_bound,
            commands::inject_gesture,
            commands::adb_ready,
            commands::adb_connect,
            commands::rotate_screen,
            commands::rotation_tick,
            commands::remove_plugin,
            commands::read_text_file,
            commands::open_path,
            commands::bootstrap_components,
            commands::open_display,
            commands::close_display,
            commands::show_key_overlay,
            commands::move_key_overlay,
            commands::hide_key_overlay,
            commands::set_overlay_mode,
            commands::notify_overlay,
            commands::show_key_panel,
            commands::hide_key_panel,
            commands::data_location,
            commands::relocate_data_dir,
            commands::reset_data_dir,
            commands::open_setup_window,
            commands::open_emulator_window,
            commands::close_emulator_window,
        ])
        .on_window_event(|window, event| {
            if window.label() == "main" {
                if let tauri::WindowEvent::CloseRequested { .. } = event {
                    let _ = crate::emulator_window::detach();
                }
            }
        })
        .run(tauri::generate_context!())
        .expect("failed to run the EasyDroid desktop app");
}

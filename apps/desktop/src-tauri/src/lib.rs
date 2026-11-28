// SPDX-License-Identifier: MIT
// Copyright (c) 2026 EasyDroid contributors

//! Tauri entry point. State is created in `setup` so a broken configuration or
//! unwritable data directory fails with a real error instead of panicking
//! inside the window.

mod commands;
mod embed;
mod state;

use tauri::Manager;

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let state = state::AppState::initialize()
                .map_err(|error| -> Box<dyn std::error::Error> { Box::new(error) })?;
            let _ = app.manage(state);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::app_info,
            commands::save_config,
            commands::start_emulator,
            commands::stop_emulator,
            commands::emulator_status,
            commands::tail_log,
            commands::list_plugins,
            commands::install_plugin,
            commands::set_plugin_enabled,
            commands::plugin_session,
            commands::plugin_call,
            commands::refresh_environment,
            commands::analyze_report,
            commands::install_translation_layer,
            commands::install_system_images,
            commands::send_key,
            commands::remove_plugin,
            commands::read_text_file,
            commands::open_path,
            commands::bootstrap_components,
            commands::embed_emulator,
            commands::resize_embed,
            commands::release_embed,
        ])
        .run(tauri::generate_context!())
        .expect("failed to run the EasyDroid desktop app");
}

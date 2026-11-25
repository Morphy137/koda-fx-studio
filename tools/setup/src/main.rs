//! Koda FX Setup: a branded wizard around the Koda FX NSIS installer.
//!
//! Without the WebView2 Runtime the wizard cannot open, so `main` checks it first and falls back
//! to the classic NSIS installer (which bootstraps WebView2). `--classic` forces that path.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;
mod disk;
mod error;
mod install;
mod install_state;
mod log;
mod payload;
mod processes;
mod version;
mod webview2;

use tauri::{WebviewUrl, WebviewWindowBuilder, WindowEvent};

pub const WINDOW_LABEL: &str = "setup";
const CLASSIC_ARG: &str = "--classic";
pub const CLOSE_REQUESTED_EVENT: &str = "setup://close-requested";

/// Runs the embedded installer with its own UI and waits for it.
fn run_classic_installer() {
    log::warn("running the classic NSIS installer");
    match payload::extract() {
        Ok(path) => match std::process::Command::new(&path).status() {
            Ok(status) => log::info(format!("classic installer exit: {status}")),
            Err(error) => log::error(format!("cannot start the classic installer: {error}")),
        },
        Err(error) => log::error(format!("cannot unpack the installer: {error}")),
    }
    payload::cleanup();
}

fn main() {
    log::info(format!("Koda FX Setup {} started", payload::APP_VERSION));
    let forced = std::env::args().any(|arg| arg == CLASSIC_ARG);
    match webview2::installed_version() {
        Some(version) if !forced => log::info(format!("WebView2 {version}")),
        _ => {
            if payload::available() {
                run_classic_installer();
            }
            return;
        }
    }

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(commands::SetupState::default())
        .setup(|app| {
            // WebView2 profile in %TEMP%, so the setup leaves nothing in %LOCALAPPDATA%.
            let data = std::env::temp_dir().join("KodaFXSetup-webview");
            WebviewWindowBuilder::new(app, WINDOW_LABEL, WebviewUrl::App("index.html".into()))
                .title("Koda FX Setup")
                .inner_size(760.0, 520.0)
                .resizable(false)
                .maximizable(false)
                .decorations(false)
                // The UI draws its own rounded frame: no square window behind it, no DWM shadow
                // (which would outline the transparent corners).
                .transparent(true)
                .shadow(false)
                .center()
                .visible(false)
                .data_directory(data)
                .build()?;
            Ok(())
        })
        .on_window_event(|window, event| {
            // The UI decides (it confirms while a job runs) and calls `setup_quit`.
            if let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = tauri::Emitter::emit(window, CLOSE_REQUESTED_EVENT, ());
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::setup_info,
            commands::setup_check_folder,
            commands::setup_pick_folder,
            commands::setup_app_running,
            commands::setup_close_app,
            commands::setup_install,
            commands::setup_cancel,
            commands::setup_uninstall,
            commands::setup_launch,
            commands::setup_open_log,
            commands::setup_ready,
            commands::setup_quit,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Koda FX Setup");
}

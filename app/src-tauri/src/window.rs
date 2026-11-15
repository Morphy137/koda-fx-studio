//! The main window: showing, hiding, closing to the tray and quitting.

use std::sync::Mutex;

use fs_core_service::AudioService;
use tauri::{AppHandle, Manager, Window, WindowEvent};

use crate::{audio, tray};

/// Label of the one window of the application.
pub const MAIN_WINDOW: &str = "main";

/// Shows the main window, restores it if minimised and focuses it.
pub fn show_main(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(MAIN_WINDOW) {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
    tray::sync(app);
}

/// Hides the main window (the application keeps running in the tray).
pub fn hide_main(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(MAIN_WINDOW) {
        let _ = window.hide();
    }
    tray::sync(app);
}

/// True when the main window is on screen (visible and not minimised).
pub fn is_main_visible(app: &AppHandle) -> bool {
    app.get_webview_window(MAIN_WINDOW).is_some_and(|window| {
        window.is_visible().unwrap_or(false) && !window.is_minimized().unwrap_or(false)
    })
}

/// Hides the window when it is shown and shows it when it is hidden.
pub fn toggle_main(app: &AppHandle) {
    if is_main_visible(app) {
        hide_main(app);
    } else {
        show_main(app);
    }
}

/// Stops the engine, saves the settings and exits.
pub fn quit(app: &AppHandle) {
    audio::shutdown(&app.state::<Mutex<AudioService>>());
    app.exit(0);
}

/// Closing the main window hides it to the tray when `close_to_tray` is on and a tray icon
/// exists (without one, hiding would strand the application); otherwise the window closes and the
/// application exits.
pub fn on_window_event(window: &Window, event: &WindowEvent) {
    let WindowEvent::CloseRequested { api, .. } = event else {
        return;
    };
    if window.label() != MAIN_WINDOW {
        return;
    }
    let app = window.app_handle();
    let close_to_tray = audio::lock(&app.state::<Mutex<AudioService>>())
        .behavior()
        .close_to_tray;
    if close_to_tray && tray::is_available(app) {
        api.prevent_close();
        hide_main(app);
    }
}

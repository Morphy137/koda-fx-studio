//! The main window: showing, hiding, closing to the tray, quitting, and keeping its bounds
//! across launches.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError, TryLockError};

use fs_core_service::{AudioService, WindowGeometry};
use tauri::{
    AppHandle, Manager, Monitor, PhysicalPosition, PhysicalSize, WebviewWindow, Window, WindowEvent,
};

use crate::{audio, offload, tray};

/// Label of the one window of the application.
pub const MAIN_WINDOW: &str = "main";

/// Part of the restored window that must lie on a monitor; otherwise it opens centred.
const MIN_VISIBLE_EDGE: i64 = 120;

/// Window state that only lives for the run.
#[derive(Default)]
pub struct WindowRuntime {
    /// The window was maximised last time but starts hidden: maximising a hidden window would
    /// show it, so it is maximised on its first show.
    maximize_on_show: AtomicBool,
    /// Last known `close_to_tray`, for a close request while the service lock is busy.
    close_to_tray: AtomicBool,
    /// Bounds waiting to be stored. While set, a job that will store them is queued.
    pending_geometry: Mutex<Option<GeometryChange>>,
}

/// What the move and resize events since the last save add up to.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct GeometryChange {
    /// The latest restored (not maximised) bounds seen.
    restored: Option<WindowGeometry>,
    maximized: bool,
}

impl GeometryChange {
    /// Adds a newer event: restored bounds replace the older ones, `None` (the window is
    /// maximised) keeps them.
    fn merge(&mut self, bounds: Option<WindowGeometry>) {
        self.maximized = bounds.is_none();
        self.restored = bounds.or(self.restored);
    }

    /// What to store, given the bounds stored before.
    fn resolve(self, previous: Option<WindowGeometry>) -> Option<WindowGeometry> {
        self.restored.or(previous).map(|geometry| WindowGeometry {
            maximized: self.maximized,
            ..geometry
        })
    }
}

/// Remembers `close_to_tray` for close requests that cannot wait for the service lock.
pub fn remember_close_to_tray(app: &AppHandle, enabled: bool) {
    app.state::<WindowRuntime>()
        .close_to_tray
        .store(enabled, Ordering::Relaxed);
}

/// Puts the hidden main window back where it was when the application last ran, if that place
/// is still on a connected monitor.
pub fn restore_geometry(app: &AppHandle) {
    let Some(window) = app.get_webview_window(MAIN_WINDOW) else {
        return;
    };
    let saved = audio::lock(&app.state::<Mutex<AudioService>>()).last_window_geometry();
    let Some(geometry) = saved else {
        return;
    };
    let monitors = window.available_monitors().unwrap_or_default();
    if !is_on_a_monitor(&geometry, &monitors) {
        return;
    }
    let _ = window.set_size(PhysicalSize::new(geometry.width, geometry.height));
    let _ = window.set_position(PhysicalPosition::new(geometry.x, geometry.y));
    if geometry.maximized {
        app.state::<WindowRuntime>()
            .maximize_on_show
            .store(true, Ordering::Relaxed);
    }
}

fn is_on_a_monitor(geometry: &WindowGeometry, monitors: &[Monitor]) -> bool {
    monitors.iter().any(|monitor| {
        let area = monitor.work_area();
        let overlap = |start: i64, len: u32, area_start: i64, area_len: u32| {
            let end = (start + i64::from(len)).min(area_start + i64::from(area_len));
            end - start.max(area_start)
        };
        overlap(
            geometry.x.into(),
            geometry.width,
            area.position.x.into(),
            area.size.width,
        ) >= MIN_VISIBLE_EDGE
            && overlap(
                geometry.y.into(),
                geometry.height,
                area.position.y.into(),
                area.size.height,
            ) >= MIN_VISIBLE_EDGE
    })
}

/// Records the main window's bounds so the next launch opens it in the same place. A maximised
/// window keeps the restored bounds it had; a minimised one records nothing. The bounds are
/// read here, on the UI thread; storing them waits for the service lock on the offload worker.
fn record_geometry(window: &Window) {
    // A hidden window only moves when its bounds are being restored.
    if !window.is_visible().unwrap_or(false) || window.is_minimized().unwrap_or(true) {
        return;
    }
    let bounds = if window.is_maximized().unwrap_or(false) {
        None
    } else {
        let (Ok(position), Ok(size)) = (window.outer_position(), window.inner_size()) else {
            return;
        };
        Some(WindowGeometry {
            x: position.x,
            y: position.y,
            width: size.width,
            height: size.height,
            maximized: false,
        })
    };
    queue_geometry(window.app_handle(), bounds);
}

/// Coalesces the stream of events a drag or resize produces: at most one save is queued, and it
/// stores whatever is latest when it gets the service lock.
fn queue_geometry(app: &AppHandle, bounds: Option<WindowGeometry>) {
    {
        let runtime = app.state::<WindowRuntime>();
        let mut pending = lock_pending(&runtime);
        let queued = pending.is_some();
        pending.get_or_insert_default().merge(bounds);
        if queued {
            return;
        }
    }
    let handle = app.clone();
    offload::run(app, move || store_geometry(&handle));
}

fn lock_pending(runtime: &WindowRuntime) -> std::sync::MutexGuard<'_, Option<GeometryChange>> {
    runtime
        .pending_geometry
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
}

fn store_geometry(app: &AppHandle) {
    let service = app.state::<Mutex<AudioService>>();
    let mut guard = audio::lock(&service);
    // Taken after the service lock, so events that arrived while waiting for it are included.
    let change = lock_pending(&app.state::<WindowRuntime>()).take();
    let Some(change) = change else {
        return;
    };
    if let Some(geometry) = change.resolve(guard.last_window_geometry()) {
        guard.record_window_geometry(geometry);
    }
}

/// `close_to_tray` without waiting on the UI thread: the stored value when the service lock is
/// free, else the last one seen.
fn close_to_tray(app: &AppHandle) -> bool {
    let service = app.state::<Mutex<AudioService>>();
    let runtime = app.state::<WindowRuntime>();
    let guard = match service.try_lock() {
        Ok(guard) => guard,
        Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
        Err(TryLockError::WouldBlock) => return runtime.close_to_tray.load(Ordering::Relaxed),
    };
    let enabled = guard.behavior().close_to_tray;
    runtime.close_to_tray.store(enabled, Ordering::Relaxed);
    enabled
}

fn maximize_if_pending(app: &AppHandle, window: &WebviewWindow) {
    if app
        .state::<WindowRuntime>()
        .maximize_on_show
        .swap(false, Ordering::Relaxed)
    {
        let _ = window.maximize();
    }
}

/// Shows the main window, restores it if minimised and focuses it.
pub fn show_main(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(MAIN_WINDOW) {
        let _ = window.unminimize();
        let _ = window.show();
        maximize_if_pending(app, &window);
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

/// Argument that asks the running instance to quit (sent by Koda FX Setup before it replaces
/// the files). Keep in sync with `tools/setup` (`QUIT_ARG`).
pub const QUIT_ARG: &str = "--quit";

/// True when `args` (a process command line) asks the running instance to quit.
pub fn is_quit_launch<I, S>(args: I) -> bool
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    args.into_iter().any(|arg| arg.as_ref() == QUIT_ARG)
}

/// Stops the engine (keeping its state for the next launch), saves the settings and exits.
pub fn quit(app: &AppHandle) {
    audio::shutdown(&app.state::<Mutex<AudioService>>());
    app.exit(0);
}

/// Closing the main window hides it to the tray when `close_to_tray` is on and a tray icon
/// exists (without one, hiding would strand the application); otherwise the window closes and the
/// application exits.
pub fn on_window_event(window: &Window, event: &WindowEvent) {
    if window.label() != MAIN_WINDOW {
        return;
    }
    let api = match event {
        WindowEvent::Moved(_) | WindowEvent::Resized(_) => {
            record_geometry(window);
            return;
        }
        WindowEvent::CloseRequested { api, .. } => api,
        _ => return,
    };
    let app = window.app_handle();
    if close_to_tray(app) && tray::is_available(app) {
        api.prevent_close();
        hide_main(app);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bounds(x: i32) -> WindowGeometry {
        WindowGeometry {
            x,
            y: 0,
            width: 1200,
            height: 800,
            maximized: false,
        }
    }

    #[test]
    fn coalesced_geometry_keeps_the_latest_bounds_and_state() {
        let mut change = GeometryChange::default();
        change.merge(Some(bounds(1)));
        change.merge(Some(bounds(2)));
        assert_eq!(change.resolve(None), Some(bounds(2)));

        // Maximising keeps the restored bounds seen just before.
        change.merge(None);
        let maximized = WindowGeometry {
            maximized: true,
            ..bounds(2)
        };
        assert_eq!(change.resolve(Some(bounds(9))), Some(maximized));

        let mut only_maximized = GeometryChange::default();
        only_maximized.merge(None);
        assert_eq!(
            only_maximized.resolve(Some(bounds(2))),
            Some(maximized),
            "falls back to the stored bounds"
        );
        assert_eq!(only_maximized.resolve(None), None);
    }

    #[test]
    fn only_the_quit_argument_asks_to_quit() {
        assert!(is_quit_launch(["koda-fx.exe", QUIT_ARG]));
        assert!(!is_quit_launch(["koda-fx.exe"]));
        assert!(!is_quit_launch(["koda-fx.exe", "--autostart"]));
    }
}

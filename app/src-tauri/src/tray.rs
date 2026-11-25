//! The system tray icon: a menu with the window toggle, the software mute, the stream mode, the
//! presets and the engine switch, kept in sync with the application state.
//!
//! Labels come from the UI dictionaries (see `fs_core_service::locale`), in the language the UI
//! stored in its preferences. The menu is rebuilt only when something it shows changed; the
//! publisher thread calls [`sync`] a few times per second and the commands call it right after
//! they change the mute, the preset or the engine.

use std::sync::{Mutex, PoisonError};
use std::thread;

use fs_core_service::locale::translate;
use fs_core_service::{AudioService, PresetEntry, PresetKind, TraySummary};
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager};

use crate::audio::lock;
use crate::notices;
use crate::offload;
use crate::stream_safe;
use crate::window;

const TRAY_ID: &str = "main";
const MENU_TOGGLE_WINDOW: &str = "tray:toggle-window";
const MENU_MUTE: &str = "tray:mute";
const MENU_STREAM_MODE: &str = "tray:stream-mode";
const MENU_ENGINE: &str = "tray:engine";
const MENU_QUIT: &str = "tray:quit";
const MENU_PRESETS: &str = "tray:presets";
const MENU_PRESET_PREFIX: &str = "tray:preset:";
const NOTICE_ACTION_FAILED: &str = "action_failed";

/// What the menu currently shows.
#[derive(Debug, Clone, PartialEq, Eq)]
struct TrayView {
    summary: TraySummary,
    window_visible: bool,
}

/// The last view applied to the tray and the presets it was built with.
#[derive(Default)]
pub struct TrayCache {
    inner: Mutex<CacheInner>,
}

#[derive(Default)]
struct CacheInner {
    view: Option<TrayView>,
    presets: Vec<PresetEntry>,
    presets_revision: Option<u64>,
}

/// True when the tray icon was created.
pub fn is_available(app: &AppHandle) -> bool {
    app.tray_by_id(TRAY_ID).is_some()
}

/// Creates the tray icon. Fails (and the application then runs without one) when there is no
/// icon to show or the system refuses it.
pub fn create(app: &AppHandle) -> tauri::Result<()> {
    let icon = app
        .default_window_icon()
        .cloned()
        .ok_or_else(|| tauri::Error::AssetNotFound("the window icon".to_owned()))?;
    let (view, presets) = current_view(app);
    let menu = build_menu(app, &view, &presets)?;
    TrayIconBuilder::with_id(TRAY_ID)
        .icon(icon)
        .tooltip(tooltip(&view))
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| {
            let handle = app.clone();
            let id = event.id().as_ref().to_owned();
            offload::run(app, move || handle_menu_event(&handle, &id));
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                window::toggle_main(tray.app_handle());
            }
        })
        .build(app)?;
    let cache = app.state::<TrayCache>();
    let mut inner = cache.inner.lock().unwrap_or_else(PoisonError::into_inner);
    inner.presets_revision = Some(view.summary.presets_revision);
    inner.presets = presets;
    inner.view = Some(view);
    Ok(())
}

/// Compares the application state with what the tray shows and rebuilds the menu if they differ.
/// Runs on the offload worker: callers may be on the UI thread and the service lock may be busy.
pub fn sync(app: &AppHandle) {
    let handle = app.clone();
    offload::run(app, move || sync_now(&handle));
}

fn sync_now(app: &AppHandle) {
    let Some(tray) = app.tray_by_id(TRAY_ID) else {
        return;
    };
    let cache = app.state::<TrayCache>();
    let (summary, fresh_presets) = {
        let known_revision = cache
            .inner
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .presets_revision;
        let service = app.state::<Mutex<AudioService>>();
        let guard = lock(&service);
        let summary = guard.tray_summary();
        let presets = (known_revision != Some(summary.presets_revision)).then(|| guard.presets());
        (summary, presets)
    };
    let view = TrayView {
        summary,
        window_visible: window::is_main_visible(app),
    };
    let mut inner = cache.inner.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(presets) = fresh_presets {
        inner.presets = presets;
        inner.presets_revision = Some(view.summary.presets_revision);
    }
    if inner.view.as_ref() == Some(&view) {
        return;
    }
    if let Ok(menu) = build_menu(app, &view, &inner.presets) {
        let _ = tray.set_menu(Some(menu));
    }
    let _ = tray.set_tooltip(Some(tooltip(&view)));
    inner.view = Some(view);
}

fn current_view(app: &AppHandle) -> (TrayView, Vec<PresetEntry>) {
    let service = app.state::<Mutex<AudioService>>();
    let guard = lock(&service);
    let view = TrayView {
        summary: guard.tray_summary(),
        window_visible: window::is_main_visible(app),
    };
    (view, guard.presets())
}

fn text(view: &TrayView, key: &str) -> String {
    translate(view.summary.locale, key)
}

/// Escapes `&`, which Windows menus read as the mnemonic marker.
fn menu_label(label: &str) -> String {
    label.replace('&', "&&")
}

fn tooltip(view: &TrayView) -> String {
    let engine = if view.summary.running {
        "tray.tooltip.engine_running"
    } else {
        "tray.tooltip.engine_stopped"
    };
    let mut parts = vec![text(view, "tray.tooltip.app"), text(view, engine)];
    if view.summary.muted {
        parts.push(text(view, "tray.tooltip.muted"));
    }
    parts.join(" \u{b7} ")
}

fn preset_label(view: &TrayView, preset: &PresetEntry) -> String {
    // A user preset, or a built-in the user renamed, shows its own name.
    match &preset.name {
        Some(name) => menu_label(name),
        None => menu_label(&text(view, &format!("audio.preset.{}", preset.id))),
    }
}

fn build_menu(
    app: &AppHandle,
    view: &TrayView,
    presets: &[PresetEntry],
) -> tauri::Result<Menu<tauri::Wry>> {
    let toggle_key = if view.window_visible {
        "tray.hide_window"
    } else {
        "tray.show_window"
    };
    let toggle = MenuItem::with_id(
        app,
        MENU_TOGGLE_WINDOW,
        text(view, toggle_key),
        true,
        None::<&str>,
    )?;
    let mute = CheckMenuItem::with_id(
        app,
        MENU_MUTE,
        text(view, "tray.mute"),
        true,
        view.summary.muted,
        None::<&str>,
    )?;
    let stream_mode = CheckMenuItem::with_id(
        app,
        MENU_STREAM_MODE,
        text(view, "tray.stream_mode"),
        true,
        view.summary.stream_mode,
        None::<&str>,
    )?;
    let preset_items = presets
        .iter()
        .map(|preset| {
            CheckMenuItem::with_id(
                app,
                format!("{MENU_PRESET_PREFIX}{}", preset.id),
                preset_label(view, preset),
                true,
                view.summary.preset.as_deref() == Some(preset.id.as_str()),
                None::<&str>,
            )
        })
        .collect::<tauri::Result<Vec<_>>>()?;
    let presets_menu = Submenu::with_id(app, MENU_PRESETS, text(view, "tray.presets"), true)?;
    let first_user = preset_items
        .iter()
        .zip(presets)
        .position(|(_, preset)| preset.kind == PresetKind::User);
    for (index, item) in preset_items.iter().enumerate() {
        if Some(index) == first_user && index > 0 {
            presets_menu.append(&PredefinedMenuItem::separator(app)?)?;
        }
        presets_menu.append(item)?;
    }
    let engine_key = if view.summary.running {
        "tray.stop_engine"
    } else {
        "tray.start_engine"
    };
    let engine = MenuItem::with_id(app, MENU_ENGINE, text(view, engine_key), true, None::<&str>)?;
    let quit = MenuItem::with_id(app, MENU_QUIT, text(view, "tray.quit"), true, None::<&str>)?;
    Menu::with_items(
        app,
        &[
            &toggle,
            &PredefinedMenuItem::separator(app)?,
            &mute,
            &stream_mode,
            &presets_menu,
            &PredefinedMenuItem::separator(app)?,
            &engine,
            &PredefinedMenuItem::separator(app)?,
            &quit,
        ],
    )
}

fn handle_menu_event(app: &AppHandle, id: &str) {
    match id {
        MENU_TOGGLE_WINDOW => window::toggle_main(app),
        MENU_MUTE => toggle_mute(app),
        MENU_STREAM_MODE => {
            stream_safe::toggle_stream_mode(app);
        }
        MENU_ENGINE => toggle_engine(app),
        MENU_QUIT => window::quit(app),
        _ => {
            if let Some(preset) = id.strip_prefix(MENU_PRESET_PREFIX) {
                apply_preset(app, preset);
            }
        }
    }
    // A check item flips by itself when clicked; this puts it back in line with the state.
    sync(app);
}

fn toggle_mute(app: &AppHandle) {
    let service = app.state::<Mutex<AudioService>>();
    let mut guard = lock(&service);
    let muted = guard.is_muted();
    guard.set_muted(!muted);
}

fn apply_preset(app: &AppHandle, id: &str) {
    let result = {
        let service = app.state::<Mutex<AudioService>>();
        lock(&service).apply_preset(id)
    };
    if let Err(error) = result {
        notices::raise_failure(app, NOTICE_ACTION_FAILED, &error);
    }
}

/// Starting the engine can take a moment, so it runs off the menu callback's thread.
fn toggle_engine(app: &AppHandle) {
    let app = app.clone();
    thread::spawn(move || {
        let result = {
            let service = app.state::<Mutex<AudioService>>();
            let mut guard = lock(&service);
            if guard.is_running() {
                guard.stop();
                Ok(())
            } else {
                guard.start()
            }
        };
        if let Err(error) = result {
            notices::raise_failure(&app, NOTICE_ACTION_FAILED, &error);
        }
        sync(&app);
    });
}

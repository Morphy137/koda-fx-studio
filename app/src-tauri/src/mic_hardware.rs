//! Tauri bridge for the Windows capture level and mute of the active microphone.
//!
//! A background thread follows the capture endpoint the engine uses and turns changes made
//! outside the app (Windows settings, another app, the device) into an event.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use fs_core_service::AudioService;
use fs_core_service::mic_hardware::{MicHardwareService, MicHardwareView, active_capture_id};
use tauri::{AppHandle, Emitter, Manager, State};

use crate::audio;

/// Payload: `MicHardwareView`. Emitted whenever the level, mute, range or bound device changed.
const CHANGED_EVENT: &str = "mic-hardware://changed";
/// How often external changes are applied.
const POLL_INTERVAL: Duration = Duration::from_millis(150);
/// How often the active capture endpoint is looked up again (hot-plug, a new saved choice).
const FOLLOW_INTERVAL: Duration = Duration::from_secs(2);

pub struct MicHardwareRuntime {
    service: MicHardwareService,
    stopped: AtomicBool,
}

impl Default for MicHardwareRuntime {
    fn default() -> Self {
        Self {
            service: MicHardwareService::platform(),
            stopped: AtomicBool::new(false),
        }
    }
}

#[tauri::command(async)]
pub fn mic_hardware_get(runtime: State<'_, MicHardwareRuntime>) -> MicHardwareView {
    runtime.service.view()
}

#[tauri::command(async)]
pub fn mic_hardware_set_level_db(
    app: AppHandle,
    runtime: State<'_, MicHardwareRuntime>,
    db: f32,
) -> MicHardwareView {
    publish(&app, runtime.service.set_level_db(db))
}

#[tauri::command(async)]
pub fn mic_hardware_set_muted(
    app: AppHandle,
    runtime: State<'_, MicHardwareRuntime>,
    muted: bool,
) -> MicHardwareView {
    publish(&app, runtime.service.set_muted(muted))
}

/// Flips the hardware capture mute of the active microphone (when ready) and emits
/// `mic-hardware://changed`.
pub fn toggle_muted(app: &AppHandle) {
    let Some(runtime) = app.try_state::<MicHardwareRuntime>() else {
        return;
    };
    let Some(level) = runtime.service.view().level else {
        return;
    };
    let _ = publish(app, runtime.service.set_muted(!level.muted));
}

fn publish(app: &AppHandle, view: MicHardwareView) -> MicHardwareView {
    let _ = app.emit(CHANGED_EVENT, &view);
    view
}

fn follow_active_endpoint(app: &AppHandle) {
    let service = app.state::<Mutex<AudioService>>();
    let (saved, devices) = {
        let audio = audio::lock(&service);
        (audio.settings().capture_device_id, audio.list_devices())
    };
    // An enumeration failure keeps the current binding rather than dropping it.
    let Ok(devices) = devices else { return };
    let active = active_capture_id(saved.as_deref(), &devices);
    let runtime = app.state::<MicHardwareRuntime>();
    if let Some(view) = runtime.service.follow(active.as_deref()) {
        let _ = app.emit(CHANGED_EVENT, &view);
    }
}

pub fn spawn_publisher(app: AppHandle) {
    thread::spawn(move || {
        let mut last_follow = Instant::now() - FOLLOW_INTERVAL;
        loop {
            if app
                .state::<MicHardwareRuntime>()
                .stopped
                .load(Ordering::Acquire)
            {
                break;
            }
            if last_follow.elapsed() >= FOLLOW_INTERVAL {
                follow_active_endpoint(&app);
                last_follow = Instant::now();
            }
            if let Some(view) = app.state::<MicHardwareRuntime>().service.poll() {
                let _ = app.emit(CHANGED_EVENT, &view);
            }
            thread::sleep(POLL_INTERVAL);
        }
    });
}

pub fn shutdown(app: &AppHandle) {
    app.state::<MicHardwareRuntime>()
        .stopped
        .store(true, Ordering::Release);
}

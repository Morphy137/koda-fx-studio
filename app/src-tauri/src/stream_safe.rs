//! Tauri bridge for Stream Safe snapshots.
use crate::audio;
use fs_core_service::{
    AudioService,
    routing_service::{RoutingService, StreamSafeSnapshot},
};
use std::sync::{
    Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, State};

pub struct StreamSafeRuntime {
    routing: RoutingService,
    visible: Mutex<bool>,
    stopped: AtomicBool,
}
impl Default for StreamSafeRuntime {
    fn default() -> Self {
        Self {
            routing: RoutingService::platform(),
            visible: Mutex::new(false),
            stopped: AtomicBool::new(false),
        }
    }
}
#[tauri::command]
pub fn stream_safe_set_visible(runtime: State<'_, StreamSafeRuntime>, visible: bool) {
    let mut current = runtime.visible.lock().unwrap_or_else(|e| e.into_inner());
    runtime.routing.set_visible(visible);
    *current = visible;
}
#[tauri::command]
pub fn stream_safe_snapshot(
    runtime: State<'_, StreamSafeRuntime>,
    service: State<'_, Mutex<AudioService>>,
) -> StreamSafeSnapshot {
    runtime.routing.snapshot(&mut audio::lock(&service))
}
#[tauri::command]
pub fn stream_safe_communications_get(service: State<'_, Mutex<AudioService>>) -> Vec<String> {
    audio::lock(&service).communications_executables()
}

#[tauri::command]
pub fn stream_safe_communications_set(
    service: State<'_, Mutex<AudioService>>,
    executables: Vec<String>,
) -> Result<Vec<String>, fs_core_service::ServiceError> {
    let mut service = audio::lock(&service);
    service.set_communications_executables(executables)?;
    Ok(service.communications_executables())
}

#[tauri::command]
pub fn stream_safe_toggle_mode(
    runtime: State<'_, StreamSafeRuntime>,
    service: State<'_, Mutex<AudioService>>,
) -> StreamSafeSnapshot {
    let mut audio = audio::lock(&service);
    audio.toggle_stream_mode();
    runtime.routing.snapshot(&mut audio)
}
pub fn shutdown(app: &AppHandle) {
    let runtime = app.state::<StreamSafeRuntime>();
    runtime.stopped.store(true, Ordering::Release);
    runtime.routing.set_visible(false);
}
pub fn spawn_publisher(app: AppHandle) {
    std::thread::spawn(move || {
        let mut last_slow = Instant::now() - Duration::from_secs(2);
        let mut last_session = last_slow;
        loop {
            let runtime = app.state::<StreamSafeRuntime>();
            if runtime.stopped.load(Ordering::Acquire) {
                break;
            }
            let visible = *runtime.visible.lock().unwrap_or_else(|e| e.into_inner());
            let interval = if visible {
                Duration::from_millis(40)
            } else {
                Duration::from_secs(2)
            };
            if last_session.elapsed() >= interval {
                runtime.routing.refresh_sessions();
                last_session = Instant::now();
            }
            if last_slow.elapsed() >= Duration::from_secs(2) {
                runtime
                    .routing
                    .refresh_devices(&audio::lock(&app.state::<Mutex<AudioService>>()));
                last_slow = Instant::now();
            }
            if visible {
                let snapshot = runtime
                    .routing
                    .snapshot(&mut audio::lock(&app.state::<Mutex<AudioService>>()));
                let _ = app.emit("stream-safe://snapshot", snapshot);
            }
            std::thread::sleep(Duration::from_millis(40));
        }
    });
}

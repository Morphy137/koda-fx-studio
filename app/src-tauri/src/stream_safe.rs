//! Tauri bridge for Stream Safe snapshots and per-app output routing.
use crate::audio;
use crate::tray;
use fs_core_service::{
    AudioService, ServiceError,
    app_routing::{RouteTarget, RoutingView, SessionRoute},
    routing_service::{RoutingService, StreamSafeSnapshot},
};
use std::sync::{
    Condvar, Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, State};

/// Every snapshot while the mixer is visible, and on any routing change.
const SNAPSHOT_EVENT: &str = "stream-safe://snapshot";
/// Publisher period while the mixer is visible (meters).
const VISIBLE_TICK: Duration = Duration::from_millis(40);
/// How often devices and routes are re-read, and sessions while the mixer is hidden. A hidden
/// publisher sleeps this long unless it is woken.
const SLOW_INTERVAL: Duration = Duration::from_secs(2);
/// A route, the routing support state or the list of outputs changed. Payload: `RoutingView`.
const ROUTING_EVENT: &str = "stream-safe://routing-changed";

pub struct StreamSafeRuntime {
    routing: RoutingService,
    visible: Mutex<bool>,
    /// Wakes the sleeping publisher when `visible` or `stopped` changes.
    wake: Condvar,
    stopped: AtomicBool,
}

impl StreamSafeRuntime {
    /// Waits for the next tick. Showing the mixer or shutting down ends the wait at once.
    fn sleep(&self, was_visible: bool) {
        let tick = if was_visible {
            VISIBLE_TICK
        } else {
            SLOW_INTERVAL
        };
        let visible = self.visible.lock().unwrap_or_else(|e| e.into_inner());
        drop(self.wake.wait_timeout_while(visible, tick, |visible| {
            *visible == was_visible && !self.stopped.load(Ordering::Acquire)
        }));
    }
}
impl Default for StreamSafeRuntime {
    fn default() -> Self {
        Self {
            routing: RoutingService::platform(),
            visible: Mutex::new(false),
            wake: Condvar::new(),
            stopped: AtomicBool::new(false),
        }
    }
}
#[tauri::command(async)]
pub fn stream_safe_set_visible(runtime: State<'_, StreamSafeRuntime>, visible: bool) {
    let mut current = runtime.visible.lock().unwrap_or_else(|e| e.into_inner());
    runtime.routing.set_visible(visible);
    *current = visible;
    runtime.wake.notify_all();
}
#[tauri::command(async)]
pub fn stream_safe_snapshot(
    runtime: State<'_, StreamSafeRuntime>,
    service: State<'_, Mutex<AudioService>>,
) -> StreamSafeSnapshot {
    runtime.routing.snapshot(&mut audio::lock(&service))
}
#[tauri::command(async)]
pub fn stream_safe_communications_get(service: State<'_, Mutex<AudioService>>) -> Vec<String> {
    audio::lock(&service).communications_executables()
}

#[tauri::command(async)]
pub fn stream_safe_communications_set(
    service: State<'_, Mutex<AudioService>>,
    executables: Vec<String>,
) -> Result<Vec<String>, fs_core_service::ServiceError> {
    let mut service = audio::lock(&service);
    service.set_communications_executables(executables)?;
    Ok(service.communications_executables())
}

/// Flips stream mode and tells every view at once: the audio snapshot (title bar), the
/// Stream Safe snapshot (mixer) and the tray menu. Shared by the command, the tray item
/// and the global shortcut.
pub fn toggle_stream_mode(app: &AppHandle) -> StreamSafeSnapshot {
    audio::lock(&app.state::<Mutex<AudioService>>()).toggle_stream_mode();
    publish_mode(app)
}

/// Emits the audio and Stream Safe snapshots and refreshes the tray after stream mode changed.
pub fn publish_mode(app: &AppHandle) -> StreamSafeSnapshot {
    let runtime = app.state::<StreamSafeRuntime>();
    let service = app.state::<Mutex<AudioService>>();
    let (audio_snapshot, snapshot) = {
        let mut audio = audio::lock(&service);
        (
            audio.observe_snapshot(),
            runtime.routing.snapshot(&mut audio),
        )
    };
    let _ = app.emit("audio://snapshot", audio_snapshot);
    let _ = app.emit(SNAPSHOT_EVENT, &snapshot);
    tray::sync(app);
    snapshot
}

#[tauri::command(async)]
pub fn stream_safe_toggle_mode(app: AppHandle) -> StreamSafeSnapshot {
    toggle_stream_mode(&app)
}

/// Opens the classic Sound control panel on its Recording tab, where "Listen to this
/// device" lives. Windows offers no settings URI for it, and writing it needs admin.
#[tauri::command(async)]
pub fn stream_safe_open_recording_devices() -> Result<(), String> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        std::process::Command::new("control.exe")
            .arg("mmsys.cpl,,1")
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
    #[cfg(not(windows))]
    Err("The Sound control panel is only available on Windows".into())
}
/// Whether per-app routing works here and why not, the outputs and the Stream mix option.
#[tauri::command(async)]
pub fn stream_safe_routing_status(
    runtime: State<'_, StreamSafeRuntime>,
    service: State<'_, Mutex<AudioService>>,
) -> RoutingView {
    runtime.routing.snapshot(&mut audio::lock(&service)).routing
}

/// Outputs an application can be sent to.
#[tauri::command(async)]
pub fn stream_safe_routing_targets(
    runtime: State<'_, StreamSafeRuntime>,
    service: State<'_, Mutex<AudioService>>,
) -> Vec<RouteTarget> {
    stream_safe_routing_status(runtime, service).targets
}

/// The persisted output of a process, read back from Windows on the last refresh.
#[tauri::command(async)]
pub fn stream_safe_routing_get(
    runtime: State<'_, StreamSafeRuntime>,
    service: State<'_, Mutex<AudioService>>,
    pid: u32,
) -> Option<SessionRoute> {
    runtime
        .routing
        .snapshot(&mut audio::lock(&service))
        .sessions
        .into_iter()
        .find(|s| s.pid == pid)
        .map(|s| s.route)
}

/// Sends an application to an output; `endpoint_id: null` returns it to the Windows default.
#[tauri::command(async)]
pub fn stream_safe_routing_set(
    app: AppHandle,
    runtime: State<'_, StreamSafeRuntime>,
    service: State<'_, Mutex<AudioService>>,
    pid: u32,
    endpoint_id: Option<String>,
) -> Result<StreamSafeSnapshot, ServiceError> {
    let result = runtime.routing.set_app_route(pid, endpoint_id);
    publish_routing(&app, &runtime, &service);
    result.map(|()| runtime.routing.snapshot(&mut audio::lock(&service)))
}

#[tauri::command(async)]
pub fn stream_safe_routing_clear(
    app: AppHandle,
    runtime: State<'_, StreamSafeRuntime>,
    service: State<'_, Mutex<AudioService>>,
    pid: u32,
) -> Result<StreamSafeSnapshot, ServiceError> {
    stream_safe_routing_set(app, runtime, service, pid, None)
}

/// Resets every application to the Windows default output (the Windows "Reset" button).
#[tauri::command(async)]
pub fn stream_safe_routing_clear_all(
    app: AppHandle,
    runtime: State<'_, StreamSafeRuntime>,
    service: State<'_, Mutex<AudioService>>,
) -> Result<StreamSafeSnapshot, ServiceError> {
    let result = runtime.routing.clear_all_routes();
    publish_routing(&app, &runtime, &service);
    result.map(|()| runtime.routing.snapshot(&mut audio::lock(&service)))
}

/// Emits the fresh snapshot and routing state, so every view (and the title bar
/// indicator) reflects a route change even when the mixer is hidden.
fn publish_routing(app: &AppHandle, runtime: &StreamSafeRuntime, service: &Mutex<AudioService>) {
    let snapshot = runtime.routing.snapshot(&mut audio::lock(service));
    let _ = app.emit(ROUTING_EVENT, snapshot.routing.clone());
    let _ = app.emit(SNAPSHOT_EVENT, snapshot);
}

pub fn shutdown(app: &AppHandle) {
    let runtime = app.state::<StreamSafeRuntime>();
    {
        // Under the mutex the publisher waits on, so the wake-up cannot be missed.
        let _visible = runtime.visible.lock().unwrap_or_else(|e| e.into_inner());
        runtime.stopped.store(true, Ordering::Release);
        runtime.wake.notify_all();
    }
    runtime.routing.set_visible(false);
}
pub fn spawn_publisher(app: AppHandle) {
    std::thread::spawn(move || {
        let mut last_slow = Instant::now() - SLOW_INTERVAL;
        let mut last_session = last_slow;
        let mut last_routing = None;
        loop {
            let runtime = app.state::<StreamSafeRuntime>();
            if runtime.stopped.load(Ordering::Acquire) {
                break;
            }
            let visible = *runtime.visible.lock().unwrap_or_else(|e| e.into_inner());
            let interval = if visible { VISIBLE_TICK } else { SLOW_INTERVAL };
            if last_session.elapsed() >= interval {
                runtime.routing.refresh_sessions();
                last_session = Instant::now();
            }
            if last_slow.elapsed() >= SLOW_INTERVAL {
                runtime.routing.refresh_devices();
                runtime.routing.refresh_listen();
                runtime.routing.refresh_routes();
                let signature = runtime.routing.routing_signature();
                if last_routing.as_ref() != Some(&signature) {
                    // Also covers routes changed outside the app (the Windows settings page).
                    if last_routing.is_some() {
                        publish_routing(&app, &runtime, &app.state::<Mutex<AudioService>>());
                    }
                    last_routing = Some(signature);
                }
                last_slow = Instant::now();
            }
            if visible {
                let snapshot = runtime
                    .routing
                    .snapshot(&mut audio::lock(&app.state::<Mutex<AudioService>>()));
                let _ = app.emit(SNAPSHOT_EVENT, snapshot);
            }
            runtime.sleep(visible);
        }
    });
}

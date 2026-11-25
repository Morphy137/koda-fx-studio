//! Global shortcut registration and dispatch via `tauri-plugin-global-shortcut`.
//!
//! Persisted bindings live in `fs-core-service` (`ShortcutBindings`). This module translates
//! those accelerator strings into OS global hotkeys, records per-target warnings when parsing
//! or OS registration fails without aborting startup or saving, and emits `shortcuts://changed`,
//! `audio://params`, `audio://snapshot`, or `mic-hardware://changed` when bindings change or
//! hotkeys fire.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Mutex, PoisonError};

use fs_core_service::{
    AudioService, AudioSnapshot, ParamValues, ServiceError, ShortcutBindings, SoundShortcut,
};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutEvent, ShortcutState};

use crate::audio::{self, emit_params, emit_snapshot};
use crate::tray;

/// Event carrying `ShortcutsState`, emitted whenever bindings are updated or reset.
pub const SHORTCUTS_CHANGED_EVENT: &str = "shortcuts://changed";

const MODULE_WARNING_PREFIX: &str = "module:";
const PRESET_WARNING_PREFIX: &str = "preset:";
const CHARACTER_WARNING_PREFIX: &str = "character:";
const SOUND_WARNING_PREFIX: &str = "sound:";

/// Code of the error a sound trigger gets while the engine is stopped: not worth reporting.
const NOT_RUNNING_CODE: &str = "audio.not_running";

#[derive(Debug, Clone, PartialEq, Eq)]
enum ShortcutTarget {
    ToggleEngine,
    ToggleMute,
    ToggleHwMute,
    ToggleMonitor,
    ToggleStreamMode,
    NextPreset,
    PrevPreset,
    ToggleFx,
    HoldFx,
    NextCharacter,
    PrevCharacter,
    RadioPtt,
    Bleep,
    StopAllSounds,
    Module(String),
    Preset(String),
    Character(String),
    Sound(String),
}

impl ShortcutTarget {
    fn warning_key(&self) -> String {
        match self {
            Self::ToggleEngine => "toggle_engine".to_owned(),
            Self::ToggleMute => "toggle_mute".to_owned(),
            Self::ToggleHwMute => "toggle_hw_mute".to_owned(),
            Self::ToggleMonitor => "toggle_monitor".to_owned(),
            Self::ToggleStreamMode => "toggle_stream_mode".to_owned(),
            Self::NextPreset => "next_preset".to_owned(),
            Self::PrevPreset => "prev_preset".to_owned(),
            Self::ToggleFx => "toggle_fx".to_owned(),
            Self::HoldFx => "hold_fx".to_owned(),
            Self::NextCharacter => "next_character".to_owned(),
            Self::PrevCharacter => "prev_character".to_owned(),
            Self::RadioPtt => "radio_ptt".to_owned(),
            Self::Bleep => "bleep".to_owned(),
            Self::StopAllSounds => "stop_all_sounds".to_owned(),
            Self::Module(id) => format!("{MODULE_WARNING_PREFIX}{id}"),
            Self::Preset(id) => format!("{PRESET_WARNING_PREFIX}{id}"),
            Self::Character(id) => format!("{CHARACTER_WARNING_PREFIX}{id}"),
            Self::Sound(id) => format!("{SOUND_WARNING_PREFIX}{id}"),
        }
    }
}

/// Configured shortcut bindings paired with per-target registration warnings.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct ShortcutsState {
    pub bindings: ShortcutBindings,
    pub warnings: BTreeMap<String, String>,
}

/// The hold-FX key is not held.
const HOLD_IDLE: u8 = 0;
/// The hold-FX key is held and master FX was off when it was pressed: release switches it off.
const HOLD_RESTORE_OFF: u8 = 1;
/// The hold-FX key is held and master FX was already on: release leaves it on.
const HOLD_RESTORE_ON: u8 = 2;

/// Managed runtime state tracking currently registered global hotkey IDs, held hotkeys,
/// warnings, and whether (and over which prior FX state) the hold-FX shortcut is held down.
#[derive(Default)]
pub struct ShortcutsRuntime {
    inner: Mutex<RuntimeInner>,
    hold_fx: AtomicU8,
}

#[derive(Default)]
struct RuntimeInner {
    registered: HashMap<u32, ShortcutTarget>,
    /// Hotkey IDs currently pressed down so OS key repeat does not retrigger actions and release
    /// handlers only run when paired with a prior press.
    held_hotkeys: HashSet<u32>,
    warnings: BTreeMap<String, String>,
}

trait HotkeyBackend {
    fn unregister_all(&self) -> Result<(), String>;
    fn register(&self, shortcut: Shortcut) -> Result<(), String>;
}

struct TauriHotkeyBackend<'a>(&'a AppHandle);

impl HotkeyBackend for TauriHotkeyBackend<'_> {
    fn unregister_all(&self) -> Result<(), String> {
        self.0
            .global_shortcut()
            .unregister_all()
            .map_err(|err| err.to_string())
    }

    fn register(&self, shortcut: Shortcut) -> Result<(), String> {
        self.0
            .global_shortcut()
            .register(shortcut)
            .map_err(|err| err.to_string())
    }
}

fn binding_entries(bindings: &ShortcutBindings) -> Vec<(ShortcutTarget, Option<&str>)> {
    let mut entries = vec![
        (
            ShortcutTarget::ToggleEngine,
            bindings.toggle_engine.as_deref(),
        ),
        (ShortcutTarget::ToggleMute, bindings.toggle_mute.as_deref()),
        (
            ShortcutTarget::ToggleHwMute,
            bindings.toggle_hw_mute.as_deref(),
        ),
        (
            ShortcutTarget::ToggleMonitor,
            bindings.toggle_monitor.as_deref(),
        ),
        (
            ShortcutTarget::ToggleStreamMode,
            bindings.toggle_stream_mode.as_deref(),
        ),
        (ShortcutTarget::NextPreset, bindings.next_preset.as_deref()),
        (ShortcutTarget::PrevPreset, bindings.prev_preset.as_deref()),
        (ShortcutTarget::ToggleFx, bindings.toggle_fx.as_deref()),
        (ShortcutTarget::HoldFx, bindings.hold_fx.as_deref()),
        (
            ShortcutTarget::NextCharacter,
            bindings.next_character.as_deref(),
        ),
        (
            ShortcutTarget::PrevCharacter,
            bindings.prev_character.as_deref(),
        ),
        (ShortcutTarget::RadioPtt, bindings.radio_ptt.as_deref()),
        (ShortcutTarget::Bleep, bindings.bleep.as_deref()),
        (
            ShortcutTarget::StopAllSounds,
            bindings.stop_all_sounds.as_deref(),
        ),
    ];
    for (id, accel) in &bindings.modules {
        entries.push((ShortcutTarget::Module(id.clone()), Some(accel.as_str())));
    }
    for (id, accel) in &bindings.presets {
        entries.push((ShortcutTarget::Preset(id.clone()), Some(accel.as_str())));
    }
    for (id, accel) in &bindings.characters {
        entries.push((ShortcutTarget::Character(id.clone()), Some(accel.as_str())));
    }
    entries
}

#[cfg(test)]
fn apply_with(
    runtime: &ShortcutsRuntime,
    backend: &dyn HotkeyBackend,
    bindings: ShortcutBindings,
) -> ShortcutsState {
    apply_with_sounds(runtime, backend, bindings, &[])
}

fn apply_with_sounds(
    runtime: &ShortcutsRuntime,
    backend: &dyn HotkeyBackend,
    bindings: ShortcutBindings,
    sounds: &[SoundShortcut],
) -> ShortcutsState {
    let mut inner = runtime.inner.lock().unwrap_or_else(PoisonError::into_inner);
    runtime.hold_fx.store(HOLD_IDLE, Ordering::Release);
    if let Err(err) = backend.unregister_all() {
        tracing::warn!("could not unregister existing global shortcuts: {err}");
    }
    inner.registered.clear();
    inner.held_hotkeys.clear();

    let mut warnings = BTreeMap::new();
    for (target, maybe_binding) in binding_entries(&bindings) {
        let Some(binding) = maybe_binding else {
            continue;
        };
        register_target(&mut inner, backend, &mut warnings, target, binding);
    }
    for sound in sounds {
        register_target(
            &mut inner,
            backend,
            &mut warnings,
            ShortcutTarget::Sound(sound.id.clone()),
            &sound.accelerator,
        );
    }

    inner.warnings = warnings.clone();
    ShortcutsState { bindings, warnings }
}

fn register_target(
    inner: &mut RuntimeInner,
    backend: &dyn HotkeyBackend,
    warnings: &mut BTreeMap<String, String>,
    target: ShortcutTarget,
    binding: &str,
) {
    let warning_key = target.warning_key();
    let shortcut = match binding.parse::<Shortcut>() {
        Ok(shortcut) => shortcut,
        Err(err) => {
            warnings.insert(warning_key, err.to_string());
            return;
        }
    };
    if inner.registered.contains_key(&shortcut.id()) {
        warnings.insert(
            warning_key,
            "shortcut already registered in this app".to_owned(),
        );
        return;
    }
    if let Err(err) = backend.register(shortcut) {
        warnings.insert(warning_key, err);
        return;
    }
    inner.registered.insert(shortcut.id(), target);
}

/// Registers persisted global shortcuts from `AudioService` during app setup.
pub fn init_from_service(app: &AppHandle) {
    let bindings = audio::lock(&app.state::<Mutex<AudioService>>())
        .shortcuts()
        .clone();
    let _ = apply(app, bindings);
}

/// Replaces all OS shortcut registrations with `bindings`, returning the new state and warnings.
pub fn apply(app: &AppHandle, bindings: ShortcutBindings) -> ShortcutsState {
    let runtime = app.state::<ShortcutsRuntime>();
    release_held_holds(app, &runtime, true);
    let backend = TauriHotkeyBackend(app);
    let sounds = app
        .try_state::<Mutex<AudioService>>()
        .map(|service| audio::lock(&service).soundboard_shortcuts())
        .unwrap_or_default();
    apply_with_sounds(&runtime, &backend, bindings, &sounds)
}

/// Registers the shortcuts again from the service (a sound's shortcut was bound, unbound or
/// removed along with its sound), records the warnings and emits `shortcuts://changed`.
pub fn reapply(app: &AppHandle) -> ShortcutsState {
    let bindings = audio::lock(&app.state::<Mutex<AudioService>>())
        .shortcuts()
        .clone();
    let state = apply(app, bindings);
    emit_changed(app, &state);
    state
}

/// The registration warning of a sound's shortcut, if any.
pub fn sound_warning(app: &AppHandle, sound_id: &str) -> Option<String> {
    let runtime = app.try_state::<ShortcutsRuntime>()?;
    let inner = runtime.inner.lock().unwrap_or_else(PoisonError::into_inner);
    inner
        .warnings
        .get(&format!("{SOUND_WARNING_PREFIX}{sound_id}"))
        .cloned()
}

/// Re-registering or shutting down unregisters held keys so their release events never arrive:
/// restore master FX if `HoldFx` was active and end `RadioPtt` if it was held.
fn release_held_holds(app: &AppHandle, runtime: &ShortcutsRuntime, emit: bool) {
    let Some(service) = app.try_state::<Mutex<AudioService>>() else {
        return;
    };
    let restored = release_held_actions(runtime, &service);
    if emit && let Some(values) = restored {
        emit_params(app, &values);
    }
}

fn release_held_actions(
    runtime: &ShortcutsRuntime,
    service: &Mutex<AudioService>,
) -> Option<ParamValues> {
    release_held_actions_with(
        runtime,
        service,
        &mut |svc| svc.trigger_radio_ptt_end(),
        &mut |svc| svc.trigger_bleep_end(),
    )
}

fn release_held_actions_with(
    runtime: &ShortcutsRuntime,
    service: &Mutex<AudioService>,
    on_radio_ptt_end: &mut dyn FnMut(&AudioService),
    on_bleep_end: &mut dyn FnMut(&AudioService),
) -> Option<ParamValues> {
    let (radio_ptt_held, bleep_held) = {
        let mut inner = runtime.inner.lock().unwrap_or_else(PoisonError::into_inner);
        let ptt_ids: Vec<u32> = inner
            .held_hotkeys
            .iter()
            .copied()
            .filter(|id| matches!(inner.registered.get(id), Some(ShortcutTarget::RadioPtt)))
            .collect();
        for id in &ptt_ids {
            inner.held_hotkeys.remove(id);
        }
        let bleep_ids: Vec<u32> = inner
            .held_hotkeys
            .iter()
            .copied()
            .filter(|id| matches!(inner.registered.get(id), Some(ShortcutTarget::Bleep)))
            .collect();
        for id in &bleep_ids {
            inner.held_hotkeys.remove(id);
        }
        (!ptt_ids.is_empty(), !bleep_ids.is_empty())
    };
    let mut guard = audio::lock(service);
    if radio_ptt_held {
        on_radio_ptt_end(&guard);
    }
    if bleep_held {
        on_bleep_end(&guard);
    }
    end_hold_fx(runtime, &mut guard)
}

/// Returns `bindings` combined with the warnings recorded by the most recent registration pass.
pub fn state_for(app: &AppHandle, bindings: ShortcutBindings) -> ShortcutsState {
    let runtime = app.state::<ShortcutsRuntime>();
    let warnings = runtime
        .inner
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .warnings
        .clone();
    ShortcutsState { bindings, warnings }
}

/// Emits `shortcuts://changed` with the updated `ShortcutsState`.
pub fn emit_changed(app: &AppHandle, state: &ShortcutsState) {
    let _ = app.emit(SHORTCUTS_CHANGED_EVENT, state);
}

/// Unregisters all global shortcuts, ends any active held shortcut, and clears runtime state.
pub fn shutdown(app: &AppHandle) {
    if let Some(runtime) = app.try_state::<ShortcutsRuntime>() {
        release_held_holds(app, &runtime, false);
        runtime.hold_fx.store(HOLD_IDLE, Ordering::Release);
        let mut inner = runtime.inner.lock().unwrap_or_else(PoisonError::into_inner);
        inner.registered.clear();
        inner.held_hotkeys.clear();
    }
    let _ = app.global_shortcut().unregister_all();
}

#[derive(Debug, PartialEq)]
enum DispatchOutcome {
    None,
    Params(ParamValues),
    ParamsAndTray(ParamValues),
    SnapshotAndTray(Box<AudioSnapshot>),
    StreamMode,
    HwMute,
}

trait DispatchEffects {
    fn toggle_engine(&mut self, service: &mut AudioService);
    fn radio_ptt_start(&mut self, service: &AudioService);
    fn radio_ptt_end(&mut self, service: &AudioService);
    fn bleep_start(&mut self, service: &AudioService);
    fn bleep_end(&mut self, service: &AudioService);
}

struct LiveDispatchEffects;

impl DispatchEffects for LiveDispatchEffects {
    fn toggle_engine(&mut self, service: &mut AudioService) {
        let result = if service.is_running() {
            service.stop();
            Ok(())
        } else {
            service.start()
        };
        if let Err(err) = result {
            tracing::warn!("global shortcut `toggle_engine` failed: {err}");
        }
    }

    fn radio_ptt_start(&mut self, service: &AudioService) {
        service.trigger_radio_ptt_start();
    }

    fn radio_ptt_end(&mut self, service: &AudioService) {
        service.trigger_radio_ptt_end();
    }

    fn bleep_start(&mut self, service: &AudioService) {
        service.trigger_bleep_start();
    }

    fn bleep_end(&mut self, service: &AudioService) {
        service.trigger_bleep_end();
    }
}

/// Handles global shortcut press/release events from `tauri-plugin-global-shortcut`.
pub fn handle_event(app: &AppHandle, shortcut: &Shortcut, event: ShortcutEvent) {
    // Global-shortcut callbacks run on the UI thread; the service lock may be busy.
    let handle = app.clone();
    let hotkey_id = shortcut.id();
    let state = event.state;
    crate::offload::run(app, move || dispatch_event(&handle, hotkey_id, state));
}

fn dispatch_event(app: &AppHandle, hotkey_id: u32, state: ShortcutState) {
    let Some(runtime) = app.try_state::<ShortcutsRuntime>() else {
        return;
    };
    let target = {
        let inner = runtime.inner.lock().unwrap_or_else(PoisonError::into_inner);
        inner.registered.get(&hotkey_id).cloned()
    };
    let Some(target) = target else {
        return;
    };
    let Some(service) = app.try_state::<Mutex<AudioService>>() else {
        return;
    };
    let mut effects = LiveDispatchEffects;
    match dispatch_hotkey_with(&runtime, &service, hotkey_id, &target, state, &mut effects) {
        DispatchOutcome::None => {}
        DispatchOutcome::Params(values) => emit_params(app, &values),
        DispatchOutcome::ParamsAndTray(values) => {
            emit_params(app, &values);
            tray::sync(app);
        }
        DispatchOutcome::SnapshotAndTray(snapshot) => {
            emit_snapshot(app, &snapshot);
            tray::sync(app);
        }
        DispatchOutcome::StreamMode => {
            crate::stream_safe::publish_mode(app);
        }
        DispatchOutcome::HwMute => {
            crate::mic_hardware::toggle_muted(app);
        }
    }
}

fn update_held_state(runtime: &ShortcutsRuntime, hotkey_id: u32, state: ShortcutState) -> bool {
    let mut inner = runtime.inner.lock().unwrap_or_else(PoisonError::into_inner);
    match state {
        ShortcutState::Pressed => inner.held_hotkeys.insert(hotkey_id),
        ShortcutState::Released => inner.held_hotkeys.remove(&hotkey_id),
    }
}

fn dispatch_hotkey_with(
    runtime: &ShortcutsRuntime,
    service: &Mutex<AudioService>,
    hotkey_id: u32,
    target: &ShortcutTarget,
    state: ShortcutState,
    effects: &mut dyn DispatchEffects,
) -> DispatchOutcome {
    if !update_held_state(runtime, hotkey_id, state) {
        return DispatchOutcome::None;
    }

    match (target, state) {
        (ShortcutTarget::ToggleEngine, ShortcutState::Pressed) => {
            let mut guard = audio::lock(service);
            effects.toggle_engine(&mut guard);
            DispatchOutcome::SnapshotAndTray(Box::new(guard.observe_snapshot()))
        }
        (ShortcutTarget::ToggleMute, ShortcutState::Pressed) => {
            let mut guard = audio::lock(service);
            let next = !guard.is_muted();
            guard.set_muted(next);
            DispatchOutcome::SnapshotAndTray(Box::new(guard.observe_snapshot()))
        }
        (ShortcutTarget::ToggleHwMute, ShortcutState::Pressed) => DispatchOutcome::HwMute,
        (ShortcutTarget::ToggleMonitor, ShortcutState::Pressed) => {
            let mut guard = audio::lock(service);
            let next = !guard.settings().monitor_enabled;
            guard.set_monitor_enabled(next);
            DispatchOutcome::SnapshotAndTray(Box::new(guard.observe_snapshot()))
        }
        (ShortcutTarget::ToggleStreamMode, ShortcutState::Pressed) => {
            audio::lock(service).toggle_stream_mode();
            DispatchOutcome::StreamMode
        }
        (ShortcutTarget::NextPreset, ShortcutState::Pressed) => {
            report_if_err(target, audio::lock(service).next_preset())
                .map_or(DispatchOutcome::None, DispatchOutcome::ParamsAndTray)
        }
        (ShortcutTarget::PrevPreset, ShortcutState::Pressed) => {
            report_if_err(target, audio::lock(service).prev_preset())
                .map_or(DispatchOutcome::None, DispatchOutcome::ParamsAndTray)
        }
        (ShortcutTarget::Preset(id), ShortcutState::Pressed) => {
            report_if_err(target, audio::lock(service).apply_preset(id))
                .map_or(DispatchOutcome::None, DispatchOutcome::ParamsAndTray)
        }
        (ShortcutTarget::Module(id), ShortcutState::Pressed) => {
            report_if_err(target, audio::lock(service).toggle_module(id))
                .map_or(DispatchOutcome::None, DispatchOutcome::Params)
        }
        (ShortcutTarget::Character(id), ShortcutState::Pressed) => {
            report_if_err(target, audio::lock(service).toggle_character(id))
                .map_or(DispatchOutcome::None, DispatchOutcome::Params)
        }
        (ShortcutTarget::NextCharacter, ShortcutState::Pressed) => {
            report_if_err(target, audio::lock(service).next_character())
                .map_or(DispatchOutcome::None, DispatchOutcome::Params)
        }
        (ShortcutTarget::PrevCharacter, ShortcutState::Pressed) => {
            report_if_err(target, audio::lock(service).prev_character())
                .map_or(DispatchOutcome::None, DispatchOutcome::Params)
        }
        (ShortcutTarget::ToggleFx, ShortcutState::Pressed) => {
            let mut guard = audio::lock(service);
            let next = !guard.param_values().fx_enabled;
            report_if_err(target, guard.set_fx_enabled(next))
                .map_or(DispatchOutcome::None, DispatchOutcome::Params)
        }
        (ShortcutTarget::HoldFx, ShortcutState::Pressed) => {
            let mut guard = audio::lock(service);
            if runtime.hold_fx.load(Ordering::Acquire) != HOLD_IDLE {
                return DispatchOutcome::None;
            }
            if guard.param_values().fx_enabled {
                runtime.hold_fx.store(HOLD_RESTORE_ON, Ordering::Release);
                return DispatchOutcome::None;
            }
            runtime.hold_fx.store(HOLD_RESTORE_OFF, Ordering::Release);
            let values = report_if_err(target, guard.set_fx_enabled(true));
            if values.is_none() {
                runtime.hold_fx.store(HOLD_IDLE, Ordering::Release);
            }
            values.map_or(DispatchOutcome::None, DispatchOutcome::Params)
        }
        (ShortcutTarget::HoldFx, ShortcutState::Released) => {
            end_hold_fx(runtime, &mut audio::lock(service))
                .map_or(DispatchOutcome::None, DispatchOutcome::Params)
        }
        (ShortcutTarget::RadioPtt, ShortcutState::Pressed) => {
            effects.radio_ptt_start(&audio::lock(service));
            DispatchOutcome::None
        }
        (ShortcutTarget::RadioPtt, ShortcutState::Released) => {
            effects.radio_ptt_end(&audio::lock(service));
            DispatchOutcome::None
        }
        (ShortcutTarget::Bleep, ShortcutState::Pressed) => {
            effects.bleep_start(&audio::lock(service));
            DispatchOutcome::None
        }
        (ShortcutTarget::Bleep, ShortcutState::Released) => {
            effects.bleep_end(&audio::lock(service));
            DispatchOutcome::None
        }
        (ShortcutTarget::StopAllSounds, ShortcutState::Pressed) => {
            if let Err(err) = audio::lock(service).soundboard_stop_all()
                && err.code() != NOT_RUNNING_CODE
            {
                tracing::warn!("global shortcut `{}` failed: {err}", target.warning_key());
            }
            DispatchOutcome::None
        }
        (ShortcutTarget::Sound(id), ShortcutState::Pressed) => {
            if let Err(err) = audio::lock(service).soundboard_trigger(id)
                && err.code() != NOT_RUNNING_CODE
            {
                tracing::warn!("global shortcut for sound `{id}` failed: {err}");
            }
            DispatchOutcome::None
        }
        (_, ShortcutState::Released) => DispatchOutcome::None,
    }
}

/// Ends a hold: master FX goes back to what it was before the key went down. `None` when no hold
/// was active or nothing needs to change.
fn end_hold_fx(runtime: &ShortcutsRuntime, service: &mut AudioService) -> Option<ParamValues> {
    let restore_on = match runtime.hold_fx.swap(HOLD_IDLE, Ordering::AcqRel) {
        HOLD_IDLE => return None,
        HOLD_RESTORE_ON => true,
        _ => false,
    };
    if service.param_values().fx_enabled == restore_on {
        return None;
    }
    report_if_err(&ShortcutTarget::HoldFx, service.set_fx_enabled(restore_on))
}

fn report_if_err(
    target: &ShortcutTarget,
    result: Result<ParamValues, ServiceError>,
) -> Option<ParamValues> {
    match result {
        Ok(values) => Some(values),
        Err(err) => {
            tracing::warn!("global shortcut `{}` failed: {err}", target.warning_key());
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};

    use fs_core_service::ParamValue;

    use super::*;

    struct FakeHotkeyBackend {
        registered: RefCell<Vec<Shortcut>>,
        fail_for: Option<Shortcut>,
        unregistered_calls: Cell<usize>,
    }

    impl FakeHotkeyBackend {
        fn new(fail_for: Option<Shortcut>) -> Self {
            Self {
                registered: RefCell::new(Vec::new()),
                fail_for,
                unregistered_calls: Cell::new(0),
            }
        }
    }

    impl HotkeyBackend for FakeHotkeyBackend {
        fn unregister_all(&self) -> Result<(), String> {
            self.unregistered_calls
                .set(self.unregistered_calls.get() + 1);
            self.registered.borrow_mut().clear();
            Ok(())
        }

        fn register(&self, shortcut: Shortcut) -> Result<(), String> {
            if self.fail_for == Some(shortcut) {
                return Err("HotKey already registered by another app".to_owned());
            }
            self.registered.borrow_mut().push(shortcut);
            Ok(())
        }
    }

    #[derive(Default)]
    struct FakeEffects {
        running: bool,
        start_calls: usize,
        stop_calls: usize,
        ptt_starts: usize,
        ptt_ends: usize,
        bleep_starts: usize,
        bleep_ends: usize,
    }

    impl DispatchEffects for FakeEffects {
        fn toggle_engine(&mut self, _service: &mut AudioService) {
            if self.running {
                self.running = false;
                self.stop_calls += 1;
            } else {
                self.running = true;
                self.start_calls += 1;
            }
        }

        fn radio_ptt_start(&mut self, _service: &AudioService) {
            self.ptt_starts += 1;
        }

        fn radio_ptt_end(&mut self, _service: &AudioService) {
            self.ptt_ends += 1;
        }

        fn bleep_start(&mut self, _service: &AudioService) {
            self.bleep_starts += 1;
        }

        fn bleep_end(&mut self, _service: &AudioService) {
            self.bleep_ends += 1;
        }
    }

    #[test]
    fn default_shortcuts_parse_and_register_without_warnings() {
        let runtime = ShortcutsRuntime::default();
        let backend = FakeHotkeyBackend::new(None);
        let state = apply_with(&runtime, &backend, ShortcutBindings::default());

        assert!(state.warnings.is_empty());
        assert_eq!(backend.unregistered_calls.get(), 1);
        assert_eq!(backend.registered.borrow().len(), 4);
        assert_eq!(runtime.inner.lock().unwrap().registered.len(), 4);
    }

    #[test]
    fn core_and_dynamic_targets_register_and_use_expected_warning_keys() {
        let mut bindings = ShortcutBindings {
            toggle_engine: Some("Ctrl+Alt+E".to_owned()),
            toggle_mute: Some("Ctrl+Alt+M".to_owned()),
            toggle_hw_mute: Some("Ctrl+Alt+H".to_owned()),
            toggle_monitor: Some("Ctrl+Alt+O".to_owned()),
            toggle_stream_mode: Some("Ctrl+Alt+S".to_owned()),
            next_preset: Some("Ctrl+Alt+Right".to_owned()),
            prev_preset: Some("Ctrl+Alt+Left".to_owned()),
            radio_ptt: Some("Ctrl+Alt+R".to_owned()),
            stop_all_sounds: Some("Ctrl+Alt+X".to_owned()),
            ..ShortcutBindings::default()
        };
        bindings
            .modules
            .insert("gate".to_owned(), "Ctrl+Alt+G".to_owned());
        bindings
            .modules
            .insert("bad_mod".to_owned(), "Ctrl+NotAKey".to_owned());
        bindings
            .presets
            .insert("podcast".to_owned(), "Ctrl+Alt+P".to_owned());
        bindings
            .characters
            .insert("robot".to_owned(), "Ctrl+Alt+B".to_owned());

        let failing_preset: Shortcut = "Ctrl+Alt+P".parse().unwrap();
        let runtime = ShortcutsRuntime::default();
        let backend = FakeHotkeyBackend::new(Some(failing_preset));
        let sounds = [SoundShortcut {
            id: "snd-1".to_owned(),
            accelerator: "Ctrl+Alt+1".to_owned(),
        }];

        let state = apply_with_sounds(&runtime, &backend, bindings, &sounds);
        assert_eq!(state.warnings.len(), 2);
        assert!(state.warnings.contains_key("module:bad_mod"));
        assert!(state.warnings.contains_key("preset:podcast"));

        let inner = runtime.inner.lock().unwrap();
        let engine_sc: Shortcut = "Ctrl+Alt+E".parse().unwrap();
        let gate_sc: Shortcut = "Ctrl+Alt+G".parse().unwrap();
        let robot_sc: Shortcut = "Ctrl+Alt+B".parse().unwrap();
        let sound_sc: Shortcut = "Ctrl+Alt+1".parse().unwrap();
        assert_eq!(
            inner.registered.get(&engine_sc.id()),
            Some(&ShortcutTarget::ToggleEngine)
        );
        assert_eq!(
            inner.registered.get(&gate_sc.id()),
            Some(&ShortcutTarget::Module("gate".to_owned()))
        );
        assert_eq!(
            inner.registered.get(&robot_sc.id()),
            Some(&ShortcutTarget::Character("robot".to_owned()))
        );
        assert_eq!(
            inner.registered.get(&sound_sc.id()),
            Some(&ShortcutTarget::Sound("snd-1".to_owned()))
        );
    }

    #[test]
    fn duplicate_target_accelerators_produce_warning_without_overwriting() {
        let mut bindings = ShortcutBindings {
            toggle_mute: Some("Ctrl+Alt+1".to_owned()),
            ..ShortcutBindings::default()
        };
        bindings
            .characters
            .insert("robot".to_owned(), "Ctrl+Alt+1".to_owned());
        let sounds = [SoundShortcut {
            id: "snd-1".to_owned(),
            accelerator: "Ctrl+Alt+1".to_owned(),
        }];

        let runtime = ShortcutsRuntime::default();
        let backend = FakeHotkeyBackend::new(None);
        let state = apply_with_sounds(&runtime, &backend, bindings, &sounds);

        assert!(state.warnings.contains_key("character:robot"));
        assert!(state.warnings.contains_key("sound:snd-1"));
        let sc: Shortcut = "Ctrl+Alt+1".parse().unwrap();
        assert_eq!(
            runtime.inner.lock().unwrap().registered.get(&sc.id()),
            Some(&ShortcutTarget::ToggleMute)
        );
    }

    #[test]
    fn parse_and_registration_failures_become_warnings_without_aborting_others() {
        let runtime = ShortcutsRuntime::default();
        let conflicting: Shortcut = "Ctrl+Shift+F9".parse().unwrap();
        let backend = FakeHotkeyBackend::new(Some(conflicting));

        let bindings = ShortcutBindings {
            next_character: Some("Ctrl+NotARealKey".to_owned()),
            prev_character: Some("Ctrl+Shift+F9".to_owned()),
            toggle_fx: None,
            hold_fx: Some("Ctrl+Shift+F12".to_owned()),
            ..Default::default()
        };

        let state = apply_with(&runtime, &backend, bindings);

        assert!(state.warnings.contains_key("next_character"));
        assert!(state.warnings.contains_key("prev_character"));
        assert!(!state.warnings.contains_key("toggle_fx"));
        assert!(!state.warnings.contains_key("hold_fx"));
        assert_eq!(backend.registered.borrow().len(), 1);
        let hold_shortcut: Shortcut = "Ctrl+Shift+F12".parse().unwrap();
        assert_eq!(
            runtime
                .inner
                .lock()
                .unwrap()
                .registered
                .get(&hold_shortcut.id()),
            Some(&ShortcutTarget::HoldFx)
        );
    }

    #[test]
    fn toggle_and_one_shot_actions_suppress_key_repeats() {
        let runtime = ShortcutsRuntime::default();
        let service = Mutex::new(AudioService::new());
        let mut effects = FakeEffects::default();

        // ToggleEngine: first Press starts, repeat Press ignored, Release ignored, second Press stops.
        let engine_out = dispatch_hotkey_with(
            &runtime,
            &service,
            1,
            &ShortcutTarget::ToggleEngine,
            ShortcutState::Pressed,
            &mut effects,
        );
        assert!(matches!(engine_out, DispatchOutcome::SnapshotAndTray(_)));
        assert_eq!(effects.start_calls, 1);
        assert_eq!(
            dispatch_hotkey_with(
                &runtime,
                &service,
                1,
                &ShortcutTarget::ToggleEngine,
                ShortcutState::Pressed,
                &mut effects,
            ),
            DispatchOutcome::None
        );
        assert_eq!(effects.start_calls, 1);
        dispatch_hotkey_with(
            &runtime,
            &service,
            1,
            &ShortcutTarget::ToggleEngine,
            ShortcutState::Released,
            &mut effects,
        );
        dispatch_hotkey_with(
            &runtime,
            &service,
            1,
            &ShortcutTarget::ToggleEngine,
            ShortcutState::Pressed,
            &mut effects,
        );
        assert_eq!(effects.stop_calls, 1);

        // ToggleMute & ToggleMonitor & ToggleStreamMode & ToggleHwMute: one trigger per press.
        let mute_snap = dispatch_hotkey_with(
            &runtime,
            &service,
            2,
            &ShortcutTarget::ToggleMute,
            ShortcutState::Pressed,
            &mut effects,
        );
        assert!(matches!(mute_snap, DispatchOutcome::SnapshotAndTray(s) if s.muted));
        assert_eq!(
            dispatch_hotkey_with(
                &runtime,
                &service,
                2,
                &ShortcutTarget::ToggleMute,
                ShortcutState::Pressed,
                &mut effects,
            ),
            DispatchOutcome::None
        );
        assert!(service.lock().unwrap().is_muted());

        let mon_snap = dispatch_hotkey_with(
            &runtime,
            &service,
            3,
            &ShortcutTarget::ToggleMonitor,
            ShortcutState::Pressed,
            &mut effects,
        );
        assert!(
            matches!(mon_snap, DispatchOutcome::SnapshotAndTray(s) if s.settings.monitor_enabled)
        );
        assert_eq!(
            dispatch_hotkey_with(
                &runtime,
                &service,
                3,
                &ShortcutTarget::ToggleMonitor,
                ShortcutState::Pressed,
                &mut effects,
            ),
            DispatchOutcome::None
        );

        assert_eq!(
            dispatch_hotkey_with(
                &runtime,
                &service,
                4,
                &ShortcutTarget::ToggleStreamMode,
                ShortcutState::Pressed,
                &mut effects,
            ),
            DispatchOutcome::StreamMode
        );
        assert_eq!(
            dispatch_hotkey_with(
                &runtime,
                &service,
                4,
                &ShortcutTarget::ToggleStreamMode,
                ShortcutState::Pressed,
                &mut effects,
            ),
            DispatchOutcome::None
        );

        assert_eq!(
            dispatch_hotkey_with(
                &runtime,
                &service,
                5,
                &ShortcutTarget::ToggleHwMute,
                ShortcutState::Pressed,
                &mut effects,
            ),
            DispatchOutcome::HwMute
        );
        assert_eq!(
            dispatch_hotkey_with(
                &runtime,
                &service,
                5,
                &ShortcutTarget::ToggleHwMute,
                ShortcutState::Pressed,
                &mut effects,
            ),
            DispatchOutcome::None
        );

        // NextPreset / PrevPreset / Preset / Module / Character / StopAllSounds.
        let next_preset = dispatch_hotkey_with(
            &runtime,
            &service,
            6,
            &ShortcutTarget::NextPreset,
            ShortcutState::Pressed,
            &mut effects,
        );
        assert!(
            matches!(next_preset, DispatchOutcome::ParamsAndTray(v) if v.preset.as_deref() == Some("podcast"))
        );
        assert_eq!(
            dispatch_hotkey_with(
                &runtime,
                &service,
                6,
                &ShortcutTarget::NextPreset,
                ShortcutState::Pressed,
                &mut effects,
            ),
            DispatchOutcome::None
        );

        let radio_preset = dispatch_hotkey_with(
            &runtime,
            &service,
            7,
            &ShortcutTarget::Preset("radio".to_owned()),
            ShortcutState::Pressed,
            &mut effects,
        );
        assert!(
            matches!(radio_preset, DispatchOutcome::ParamsAndTray(v) if v.preset.as_deref() == Some("radio"))
        );

        let gate_toggle = dispatch_hotkey_with(
            &runtime,
            &service,
            8,
            &ShortcutTarget::Module("gate".to_owned()),
            ShortcutState::Pressed,
            &mut effects,
        );
        assert!(
            matches!(gate_toggle, DispatchOutcome::Params(v) if v.values.get("gate.enabled") == Some(&ParamValue::Bool(true)))
        );

        let robot_on = dispatch_hotkey_with(
            &runtime,
            &service,
            9,
            &ShortcutTarget::Character("robot".to_owned()),
            ShortcutState::Pressed,
            &mut effects,
        );
        assert!(
            matches!(robot_on, DispatchOutcome::Params(v) if v.character.as_deref() == Some("robot"))
        );
        dispatch_hotkey_with(
            &runtime,
            &service,
            9,
            &ShortcutTarget::Character("robot".to_owned()),
            ShortcutState::Released,
            &mut effects,
        );
        let robot_off = dispatch_hotkey_with(
            &runtime,
            &service,
            9,
            &ShortcutTarget::Character("robot".to_owned()),
            ShortcutState::Pressed,
            &mut effects,
        );
        assert!(
            matches!(robot_off, DispatchOutcome::Params(v) if v.character.as_deref() == Some("none"))
        );

        assert_eq!(
            dispatch_hotkey_with(
                &runtime,
                &service,
                10,
                &ShortcutTarget::StopAllSounds,
                ShortcutState::Pressed,
                &mut effects,
            ),
            DispatchOutcome::None
        );
    }

    #[test]
    fn radio_ptt_fires_once_per_press_and_release_and_cleans_up_when_reapplied() {
        let runtime = ShortcutsRuntime::default();
        let backend = FakeHotkeyBackend::new(None);
        let bindings = ShortcutBindings {
            radio_ptt: Some("Ctrl+Alt+R".to_owned()),
            ..ShortcutBindings::default()
        };
        let sc: Shortcut = "Ctrl+Alt+R".parse().unwrap();
        apply_with(&runtime, &backend, bindings.clone());

        let service = Mutex::new(AudioService::new());
        let mut effects = FakeEffects::default();

        // Stray release before press is ignored.
        dispatch_hotkey_with(
            &runtime,
            &service,
            sc.id(),
            &ShortcutTarget::RadioPtt,
            ShortcutState::Released,
            &mut effects,
        );
        assert_eq!((effects.ptt_starts, effects.ptt_ends), (0, 0));

        // First press starts once; OS repeats do not retrigger.
        dispatch_hotkey_with(
            &runtime,
            &service,
            sc.id(),
            &ShortcutTarget::RadioPtt,
            ShortcutState::Pressed,
            &mut effects,
        );
        dispatch_hotkey_with(
            &runtime,
            &service,
            sc.id(),
            &ShortcutTarget::RadioPtt,
            ShortcutState::Pressed,
            &mut effects,
        );
        assert_eq!((effects.ptt_starts, effects.ptt_ends), (1, 0));

        // Release ends once; second stray release ignored.
        dispatch_hotkey_with(
            &runtime,
            &service,
            sc.id(),
            &ShortcutTarget::RadioPtt,
            ShortcutState::Released,
            &mut effects,
        );
        dispatch_hotkey_with(
            &runtime,
            &service,
            sc.id(),
            &ShortcutTarget::RadioPtt,
            ShortcutState::Released,
            &mut effects,
        );
        assert_eq!((effects.ptt_starts, effects.ptt_ends), (1, 1));

        // Press again, then simulate re-apply/shutdown cleanup while held.
        dispatch_hotkey_with(
            &runtime,
            &service,
            sc.id(),
            &ShortcutTarget::RadioPtt,
            ShortcutState::Pressed,
            &mut effects,
        );
        assert_eq!((effects.ptt_starts, effects.ptt_ends), (2, 1));

        let mut cleanup_ends = 0;
        release_held_actions_with(&runtime, &service, &mut |_| cleanup_ends += 1, &mut |_| {});
        assert_eq!(cleanup_ends, 1);
        assert!(runtime.inner.lock().unwrap().held_hotkeys.is_empty());

        // Late OS release after cleanup is ignored.
        dispatch_hotkey_with(
            &runtime,
            &service,
            sc.id(),
            &ShortcutTarget::RadioPtt,
            ShortcutState::Released,
            &mut effects,
        );
        assert_eq!(effects.ptt_ends, 1);
    }

    #[test]
    fn bleep_fires_once_per_press_and_release_and_cleans_up_when_reapplied() {
        let runtime = ShortcutsRuntime::default();
        let backend = FakeHotkeyBackend::new(None);
        let bindings = ShortcutBindings {
            bleep: Some("Ctrl+Alt+B".to_owned()),
            ..ShortcutBindings::default()
        };
        let sc: Shortcut = "Ctrl+Alt+B".parse().unwrap();
        apply_with(&runtime, &backend, bindings);

        let service = Mutex::new(AudioService::new());
        let mut effects = FakeEffects::default();

        dispatch_hotkey_with(
            &runtime,
            &service,
            sc.id(),
            &ShortcutTarget::Bleep,
            ShortcutState::Released,
            &mut effects,
        );
        assert_eq!((effects.bleep_starts, effects.bleep_ends), (0, 0));

        dispatch_hotkey_with(
            &runtime,
            &service,
            sc.id(),
            &ShortcutTarget::Bleep,
            ShortcutState::Pressed,
            &mut effects,
        );
        dispatch_hotkey_with(
            &runtime,
            &service,
            sc.id(),
            &ShortcutTarget::Bleep,
            ShortcutState::Pressed,
            &mut effects,
        );
        assert_eq!((effects.bleep_starts, effects.bleep_ends), (1, 0));

        dispatch_hotkey_with(
            &runtime,
            &service,
            sc.id(),
            &ShortcutTarget::Bleep,
            ShortcutState::Released,
            &mut effects,
        );
        assert_eq!((effects.bleep_starts, effects.bleep_ends), (1, 1));

        dispatch_hotkey_with(
            &runtime,
            &service,
            sc.id(),
            &ShortcutTarget::Bleep,
            ShortcutState::Pressed,
            &mut effects,
        );
        assert_eq!((effects.bleep_starts, effects.bleep_ends), (2, 1));

        let mut cleanup_ends = 0;
        release_held_actions_with(&runtime, &service, &mut |_| {}, &mut |_| cleanup_ends += 1);
        assert_eq!(cleanup_ends, 1);
        assert!(runtime.inner.lock().unwrap().held_hotkeys.is_empty());

        dispatch_hotkey_with(
            &runtime,
            &service,
            sc.id(),
            &ShortcutTarget::Bleep,
            ShortcutState::Released,
            &mut effects,
        );
        assert_eq!(effects.bleep_ends, 1);
    }

    #[test]
    fn press_actions_and_hold_fx_ignore_repeats_and_trigger_properly() {
        let runtime = ShortcutsRuntime::default();
        let service = Mutex::new(AudioService::new());
        let mut effects = FakeEffects::default();

        // Start with FX off so hold_fx press turns it on.
        service.lock().unwrap().set_fx_enabled(false).unwrap();

        // Hold FX press -> enables FX.
        let first_press = dispatch_hotkey_with(
            &runtime,
            &service,
            20,
            &ShortcutTarget::HoldFx,
            ShortcutState::Pressed,
            &mut effects,
        );
        assert!(matches!(first_press, DispatchOutcome::Params(v) if v.fx_enabled));

        // Repeat press while held -> ignored.
        let repeat_press = dispatch_hotkey_with(
            &runtime,
            &service,
            20,
            &ShortcutTarget::HoldFx,
            ShortcutState::Pressed,
            &mut effects,
        );
        assert_eq!(repeat_press, DispatchOutcome::None);
        assert!(service.lock().unwrap().param_values().fx_enabled);

        // Release -> disables FX.
        let release = dispatch_hotkey_with(
            &runtime,
            &service,
            20,
            &ShortcutTarget::HoldFx,
            ShortcutState::Released,
            &mut effects,
        );
        assert!(matches!(release, DispatchOutcome::Params(v) if !v.fx_enabled));

        // Stray release without prior press -> ignored.
        let stray_release = dispatch_hotkey_with(
            &runtime,
            &service,
            20,
            &ShortcutTarget::HoldFx,
            ShortcutState::Released,
            &mut effects,
        );
        assert_eq!(stray_release, DispatchOutcome::None);

        // Toggle FX flips state on Press only.
        assert_eq!(
            dispatch_hotkey_with(
                &runtime,
                &service,
                21,
                &ShortcutTarget::ToggleFx,
                ShortcutState::Released,
                &mut effects,
            ),
            DispatchOutcome::None
        );
        let toggled_on = dispatch_hotkey_with(
            &runtime,
            &service,
            21,
            &ShortcutTarget::ToggleFx,
            ShortcutState::Pressed,
            &mut effects,
        );
        assert!(matches!(toggled_on, DispatchOutcome::Params(v) if v.fx_enabled));

        // Next / prev character work on Press only.
        let next = dispatch_hotkey_with(
            &runtime,
            &service,
            22,
            &ShortcutTarget::NextCharacter,
            ShortcutState::Pressed,
            &mut effects,
        );
        assert!(
            matches!(next, DispatchOutcome::Params(v) if v.character.as_deref() == Some("high"))
        );
        assert_eq!(
            dispatch_hotkey_with(
                &runtime,
                &service,
                23,
                &ShortcutTarget::PrevCharacter,
                ShortcutState::Released,
                &mut effects,
            ),
            DispatchOutcome::None
        );
        let prev = dispatch_hotkey_with(
            &runtime,
            &service,
            23,
            &ShortcutTarget::PrevCharacter,
            ShortcutState::Pressed,
            &mut effects,
        );
        assert!(
            matches!(prev, DispatchOutcome::Params(v) if v.character.as_deref() == Some("none"))
        );
    }

    #[test]
    fn hold_fx_when_already_enabled_changes_nothing_on_press_or_release() {
        let runtime = ShortcutsRuntime::default();
        let service = Mutex::new(AudioService::new());
        let mut effects = FakeEffects::default();
        assert!(service.lock().unwrap().param_values().fx_enabled);

        assert_eq!(
            dispatch_hotkey_with(
                &runtime,
                &service,
                20,
                &ShortcutTarget::HoldFx,
                ShortcutState::Pressed,
                &mut effects,
            ),
            DispatchOutcome::None
        );
        assert_eq!(
            dispatch_hotkey_with(
                &runtime,
                &service,
                20,
                &ShortcutTarget::HoldFx,
                ShortcutState::Pressed,
                &mut effects,
            ),
            DispatchOutcome::None
        );
        assert_eq!(
            dispatch_hotkey_with(
                &runtime,
                &service,
                20,
                &ShortcutTarget::HoldFx,
                ShortcutState::Released,
                &mut effects,
            ),
            DispatchOutcome::None
        );
        assert!(service.lock().unwrap().param_values().fx_enabled);
        assert_eq!(runtime.hold_fx.load(Ordering::Acquire), HOLD_IDLE);
    }

    #[test]
    fn hold_fx_release_restores_on_even_if_fx_were_toggled_off_during_the_hold() {
        let runtime = ShortcutsRuntime::default();
        let service = Mutex::new(AudioService::new());
        let mut effects = FakeEffects::default();

        dispatch_hotkey_with(
            &runtime,
            &service,
            20,
            &ShortcutTarget::HoldFx,
            ShortcutState::Pressed,
            &mut effects,
        );
        let toggled = dispatch_hotkey_with(
            &runtime,
            &service,
            21,
            &ShortcutTarget::ToggleFx,
            ShortcutState::Pressed,
            &mut effects,
        );
        assert!(matches!(toggled, DispatchOutcome::Params(v) if !v.fx_enabled));

        let released = dispatch_hotkey_with(
            &runtime,
            &service,
            20,
            &ShortcutTarget::HoldFx,
            ShortcutState::Released,
            &mut effects,
        );
        assert!(matches!(released, DispatchOutcome::Params(v) if v.fx_enabled));
    }

    #[test]
    fn ending_a_hold_in_progress_restores_fx_that_were_off() {
        let runtime = ShortcutsRuntime::default();
        let service = Mutex::new(AudioService::new());
        let mut effects = FakeEffects::default();
        service.lock().unwrap().set_fx_enabled(false).unwrap();

        let pressed = dispatch_hotkey_with(
            &runtime,
            &service,
            20,
            &ShortcutTarget::HoldFx,
            ShortcutState::Pressed,
            &mut effects,
        );
        assert!(matches!(pressed, DispatchOutcome::Params(v) if v.fx_enabled));

        let restored = release_held_actions(&runtime, &service).unwrap();
        assert!(!restored.fx_enabled);
        assert!(release_held_actions(&runtime, &service).is_none());

        // Late release after cleanup is ignored.
        assert_eq!(
            dispatch_hotkey_with(
                &runtime,
                &service,
                20,
                &ShortcutTarget::HoldFx,
                ShortcutState::Released,
                &mut effects,
            ),
            DispatchOutcome::None
        );
        assert!(!service.lock().unwrap().param_values().fx_enabled);
    }

    #[test]
    fn reapplying_shortcuts_clears_prior_warnings_and_resets_held_flag() {
        let runtime = ShortcutsRuntime::default();
        let conflicting: Shortcut = "Ctrl+Shift+F9".parse().unwrap();
        let failing_backend = FakeHotkeyBackend::new(Some(conflicting));

        let with_warning = apply_with(&runtime, &failing_backend, ShortcutBindings::default());
        assert!(with_warning.warnings.contains_key("prev_character"));

        runtime.hold_fx.store(HOLD_RESTORE_OFF, Ordering::Release);
        let clean_backend = FakeHotkeyBackend::new(None);
        let cleared = apply_with(&runtime, &clean_backend, ShortcutBindings::default());

        assert!(cleared.warnings.is_empty());
        assert_eq!(runtime.hold_fx.load(Ordering::Acquire), HOLD_IDLE);

        let json = serde_json::to_value(&with_warning).unwrap();
        assert!(json["bindings"]["next_character"].is_string());
        assert!(json["warnings"]["prev_character"].is_string());
    }

    fn sound(id: &str, accelerator: &str) -> SoundShortcut {
        SoundShortcut {
            id: id.to_owned(),
            accelerator: accelerator.to_owned(),
        }
    }

    #[test]
    fn sound_shortcuts_register_next_to_the_actions_and_failures_become_warnings() {
        let runtime = ShortcutsRuntime::default();
        let taken: Shortcut = "Ctrl+Alt+2".parse().unwrap();
        let backend = FakeHotkeyBackend::new(Some(taken));
        let sounds = [
            sound("snd-1", "Ctrl+Alt+1"),
            sound("snd-2", "Ctrl+Alt+2"),
            sound("snd-3", "Ctrl+NotARealKey"),
        ];
        let state = apply_with_sounds(&runtime, &backend, ShortcutBindings::default(), &sounds);

        assert_eq!(state.warnings.len(), 2);
        assert!(state.warnings.contains_key("sound:snd-2"));
        assert!(state.warnings.contains_key("sound:snd-3"));
        assert_eq!(backend.registered.borrow().len(), 5);
        let inner = runtime.inner.lock().unwrap();
        assert_eq!(inner.registered.len(), 5);
        let first: Shortcut = "Ctrl+Alt+1".parse().unwrap();
        assert_eq!(
            inner.registered.get(&first.id()),
            Some(&ShortcutTarget::Sound("snd-1".to_owned()))
        );
    }

    #[test]
    fn a_removed_sound_is_unregistered_by_the_next_pass() {
        let runtime = ShortcutsRuntime::default();
        let backend = FakeHotkeyBackend::new(None);
        let sounds = [sound("snd-1", "Ctrl+Alt+1")];
        apply_with_sounds(&runtime, &backend, ShortcutBindings::default(), &sounds);
        assert_eq!(backend.registered.borrow().len(), 5);

        let state = apply_with_sounds(&runtime, &backend, ShortcutBindings::default(), &[]);
        assert!(state.warnings.is_empty());
        assert_eq!(backend.registered.borrow().len(), 4);
        assert!(
            runtime
                .inner
                .lock()
                .unwrap()
                .registered
                .values()
                .all(|target| !matches!(target, ShortcutTarget::Sound(_)))
        );
    }

    #[test]
    fn a_sound_hotkey_fires_on_press_only_and_ignores_key_repeat() {
        let runtime = ShortcutsRuntime::default();
        let service = Mutex::new(AudioService::new());
        let mut effects = FakeEffects::default();
        let target = ShortcutTarget::Sound("snd-404".to_owned());

        // First press triggers soundboard_trigger; repeat is ignored; release resets.
        assert_eq!(
            dispatch_hotkey_with(
                &runtime,
                &service,
                7,
                &target,
                ShortcutState::Pressed,
                &mut effects,
            ),
            DispatchOutcome::None
        );
        assert!(runtime.inner.lock().unwrap().held_hotkeys.contains(&7));
        assert_eq!(
            dispatch_hotkey_with(
                &runtime,
                &service,
                7,
                &target,
                ShortcutState::Pressed,
                &mut effects,
            ),
            DispatchOutcome::None
        );
        assert_eq!(
            dispatch_hotkey_with(
                &runtime,
                &service,
                7,
                &target,
                ShortcutState::Released,
                &mut effects,
            ),
            DispatchOutcome::None
        );
        assert!(!runtime.inner.lock().unwrap().held_hotkeys.contains(&7));
    }

    #[test]
    fn registering_again_forgets_held_hotkeys() {
        let runtime = ShortcutsRuntime::default();
        let backend = FakeHotkeyBackend::new(None);
        runtime.inner.lock().unwrap().held_hotkeys.insert(7);
        apply_with_sounds(&runtime, &backend, ShortcutBindings::default(), &[]);
        assert!(runtime.inner.lock().unwrap().held_hotkeys.is_empty());
    }
}

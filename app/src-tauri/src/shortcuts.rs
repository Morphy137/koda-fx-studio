//! Global shortcut registration and dispatch via `tauri-plugin-global-shortcut`.
//!
//! Persisted bindings live in `fs-core-service` (`ShortcutBindings`). This module translates
//! those accelerator strings into OS global hotkeys, records per-action warnings when parsing
//! or OS registration fails without aborting startup or saving, and emits `shortcuts://changed`
//! / `audio://params` when bindings change or hotkeys fire.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Mutex, PoisonError};

use fs_core_service::{AudioService, ParamValues, ServiceError, ShortcutBindings, SoundShortcut};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutEvent, ShortcutState};

use crate::audio::{self, emit_params};

/// Event carrying `ShortcutsState`, emitted whenever bindings are updated or reset.
pub const SHORTCUTS_CHANGED_EVENT: &str = "shortcuts://changed";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ShortcutAction {
    NextCharacter,
    PrevCharacter,
    ToggleFx,
    HoldFx,
    ToggleStreamMode,
}

impl ShortcutAction {
    const fn key(self) -> &'static str {
        match self {
            Self::NextCharacter => "next_character",
            Self::PrevCharacter => "prev_character",
            Self::ToggleFx => "toggle_fx",
            Self::HoldFx => "hold_fx",
            Self::ToggleStreamMode => "toggle_stream_mode",
        }
    }
}

/// Prefix of the warning key of a sound's shortcut: `sound:<sound id>`.
const SOUND_WARNING_PREFIX: &str = "sound:";

/// Configured shortcut bindings paired with per-action registration warnings.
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

/// Managed runtime state tracking currently registered global hotkey IDs, warnings, and
/// whether (and over which prior FX state) the hold-FX shortcut is held down.
#[derive(Default)]
pub struct ShortcutsRuntime {
    inner: Mutex<RuntimeInner>,
    hold_fx: AtomicU8,
    stream_mode_held: AtomicBool,
}

#[derive(Default)]
struct RuntimeInner {
    registered: HashMap<u32, ShortcutAction>,
    /// Hotkey id to the id of the sound it triggers.
    sounds: HashMap<u32, String>,
    /// Sound hotkeys that are down right now, so that OS key repeat does not retrigger them.
    held_sounds: HashSet<u32>,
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

fn binding_entries(bindings: &ShortcutBindings) -> [(ShortcutAction, Option<&str>); 5] {
    [
        (
            ShortcutAction::NextCharacter,
            bindings.next_character.as_deref(),
        ),
        (
            ShortcutAction::PrevCharacter,
            bindings.prev_character.as_deref(),
        ),
        (ShortcutAction::ToggleFx, bindings.toggle_fx.as_deref()),
        (ShortcutAction::HoldFx, bindings.hold_fx.as_deref()),
        (
            ShortcutAction::ToggleStreamMode,
            bindings.toggle_stream_mode.as_deref(),
        ),
    ]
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
    runtime.stream_mode_held.store(false, Ordering::Release);
    if let Err(err) = backend.unregister_all() {
        eprintln!("could not unregister existing global shortcuts: {err}");
    }
    inner.registered.clear();
    inner.sounds.clear();
    inner.held_sounds.clear();

    let mut warnings = BTreeMap::new();
    for (action, maybe_binding) in binding_entries(&bindings) {
        let Some(binding) = maybe_binding else {
            continue;
        };
        let shortcut = match binding.parse::<Shortcut>() {
            Ok(shortcut) => shortcut,
            Err(err) => {
                warnings.insert(action.key().to_owned(), err.to_string());
                continue;
            }
        };
        if let Err(err) = backend.register(shortcut) {
            warnings.insert(action.key().to_owned(), err);
            continue;
        }
        inner.registered.insert(shortcut.id(), action);
    }
    for sound in sounds {
        let warning_key = format!("{SOUND_WARNING_PREFIX}{}", sound.id);
        let shortcut = match sound.accelerator.parse::<Shortcut>() {
            Ok(shortcut) => shortcut,
            Err(err) => {
                warnings.insert(warning_key, err.to_string());
                continue;
            }
        };
        if inner.registered.contains_key(&shortcut.id())
            || inner.sounds.contains_key(&shortcut.id())
        {
            warnings.insert(
                warning_key,
                "shortcut already registered in this app".to_owned(),
            );
            continue;
        }
        if let Err(err) = backend.register(shortcut) {
            warnings.insert(warning_key, err);
            continue;
        }
        inner.sounds.insert(shortcut.id(), sound.id.clone());
    }

    inner.warnings = warnings.clone();
    ShortcutsState { bindings, warnings }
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
    release_held_hold_fx(app, &runtime);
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

/// Re-registering unregisters the hold-FX key, so its release event would never arrive: end a
/// hold in progress now so master FX returns to the state it had before the press.
fn release_held_hold_fx(app: &AppHandle, runtime: &ShortcutsRuntime) {
    let Some(service) = app.try_state::<Mutex<AudioService>>() else {
        return;
    };
    let restored = end_hold_fx(runtime, &mut audio::lock(&service));
    if let Some(values) = restored {
        emit_params(app, &values);
    }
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

/// Unregisters all global shortcuts and clears runtime hotkey state on exit.
pub fn shutdown(app: &AppHandle) {
    if let Some(runtime) = app.try_state::<ShortcutsRuntime>() {
        runtime.hold_fx.store(HOLD_IDLE, Ordering::Release);
        runtime
            .inner
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .registered
            .clear();
        let mut inner = runtime.inner.lock().unwrap_or_else(PoisonError::into_inner);
        inner.sounds.clear();
        inner.held_sounds.clear();
    }
    let _ = app.global_shortcut().unregister_all();
}

/// Handles global shortcut press/release events from `tauri-plugin-global-shortcut`.
pub fn handle_event(app: &AppHandle, shortcut: &Shortcut, event: ShortcutEvent) {
    let Some(runtime) = app.try_state::<ShortcutsRuntime>() else {
        return;
    };
    let (action, sound) = {
        let inner = runtime.inner.lock().unwrap_or_else(PoisonError::into_inner);
        (
            inner.registered.get(&shortcut.id()).copied(),
            inner.sounds.get(&shortcut.id()).cloned(),
        )
    };
    let Some(service) = app.try_state::<Mutex<AudioService>>() else {
        return;
    };
    if let Some(sound) = sound {
        if let Err(err) = execute_sound(&runtime, &service, shortcut.id(), &sound, event.state)
            && err.code() != NOT_RUNNING_CODE
        {
            eprintln!("global shortcut for sound `{sound}` failed: {err}");
        }
        return;
    }
    let Some(action) = action else {
        return;
    };
    if action == ShortcutAction::ToggleStreamMode {
        if dispatch_stream_mode_action(&runtime, &service, event.state) {
            let snapshot = audio::lock(&service).observe_snapshot();
            let _ = app.emit("audio://snapshot", snapshot);
        }
        return;
    }
    if let Some(values) = execute_action(&runtime, &service, action, event.state) {
        emit_params(app, &values);
    }
}

fn dispatch_stream_mode_action(
    runtime: &ShortcutsRuntime,
    service: &Mutex<AudioService>,
    state: ShortcutState,
) -> bool {
    let mut changed = false;
    dispatch_stream_mode(runtime, state, || {
        audio::lock(service).toggle_stream_mode();
        changed = true;
    });
    changed
}

fn dispatch_stream_mode(
    runtime: &ShortcutsRuntime,
    state: ShortcutState,
    mut toggle: impl FnMut(),
) {
    match state {
        ShortcutState::Released => runtime.stream_mode_held.store(false, Ordering::Release),
        ShortcutState::Pressed if !runtime.stream_mode_held.swap(true, Ordering::AcqRel) => {
            toggle()
        }
        ShortcutState::Pressed => {}
    }
}

/// Code of the error a sound trigger gets while the engine is stopped: not worth reporting.
const NOT_RUNNING_CODE: &str = "audio.not_running";

/// Triggers the sound on the key press only, and ignores OS key repeat while the key is down.
fn execute_sound(
    runtime: &ShortcutsRuntime,
    service: &Mutex<AudioService>,
    hotkey_id: u32,
    sound: &str,
    state: ShortcutState,
) -> Result<(), ServiceError> {
    let mut inner = runtime.inner.lock().unwrap_or_else(PoisonError::into_inner);
    match state {
        ShortcutState::Released => {
            inner.held_sounds.remove(&hotkey_id);
            Ok(())
        }
        ShortcutState::Pressed if !inner.held_sounds.insert(hotkey_id) => Ok(()),
        ShortcutState::Pressed => {
            drop(inner);
            audio::lock(service).soundboard_trigger(sound)
        }
    }
}

fn execute_action(
    runtime: &ShortcutsRuntime,
    service: &Mutex<AudioService>,
    action: ShortcutAction,
    state: ShortcutState,
) -> Option<ParamValues> {
    match (action, state) {
        (ShortcutAction::NextCharacter, ShortcutState::Pressed) => {
            report_if_err(action, audio::lock(service).next_character())
        }
        (ShortcutAction::PrevCharacter, ShortcutState::Pressed) => {
            report_if_err(action, audio::lock(service).prev_character())
        }
        (ShortcutAction::ToggleFx, ShortcutState::Pressed) => {
            let mut guard = audio::lock(service);
            let next = !guard.param_values().fx_enabled;
            report_if_err(action, guard.set_fx_enabled(next))
        }
        (ShortcutAction::HoldFx, ShortcutState::Pressed) => {
            let mut guard = audio::lock(service);
            // Ignore OS key-repeat events while the hold-FX hotkey is already held down.
            if runtime.hold_fx.load(Ordering::Acquire) != HOLD_IDLE {
                return None;
            }
            if guard.param_values().fx_enabled {
                runtime.hold_fx.store(HOLD_RESTORE_ON, Ordering::Release);
                return None;
            }
            runtime.hold_fx.store(HOLD_RESTORE_OFF, Ordering::Release);
            let values = report_if_err(action, guard.set_fx_enabled(true));
            if values.is_none() {
                runtime.hold_fx.store(HOLD_IDLE, Ordering::Release);
            }
            values
        }
        (ShortcutAction::HoldFx, ShortcutState::Released) => {
            end_hold_fx(runtime, &mut audio::lock(service))
        }
        _ => None,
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
    report_if_err(ShortcutAction::HoldFx, service.set_fx_enabled(restore_on))
}

fn report_if_err(
    action: ShortcutAction,
    result: Result<ParamValues, ServiceError>,
) -> Option<ParamValues> {
    match result {
        Ok(values) => Some(values),
        Err(err) => {
            eprintln!("global shortcut `{}` failed: {err}", action.key());
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};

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

    #[test]
    fn stream_mode_dispatch_toggles_service_and_ignores_repeat() {
        let runtime = ShortcutsRuntime::default();
        let service = Mutex::new(AudioService::new());
        dispatch_stream_mode_action(&runtime, &service, ShortcutState::Pressed);
        assert!(
            serde_json::to_value(audio::lock(&service).snapshot()).unwrap()["stream_mode_active"]
                == true
        );
        dispatch_stream_mode_action(&runtime, &service, ShortcutState::Pressed);
        assert!(
            serde_json::to_value(audio::lock(&service).snapshot()).unwrap()["stream_mode_active"]
                == true
        );
        dispatch_stream_mode_action(&runtime, &service, ShortcutState::Released);
        dispatch_stream_mode_action(&runtime, &service, ShortcutState::Pressed);
        assert!(
            serde_json::to_value(audio::lock(&service).snapshot()).unwrap()["stream_mode_active"]
                == false
        );
    }

    #[test]
    fn stream_mode_dispatch_toggles_once_per_press() {
        let runtime = ShortcutsRuntime::default();
        let mut calls = 0;
        let mut toggle = || {
            calls += 1;
        };
        dispatch_stream_mode(&runtime, ShortcutState::Pressed, &mut toggle);
        dispatch_stream_mode(&runtime, ShortcutState::Pressed, &mut toggle);
        dispatch_stream_mode(&runtime, ShortcutState::Released, &mut toggle);
        dispatch_stream_mode(&runtime, ShortcutState::Pressed, &mut toggle);
        assert_eq!(calls, 2);
    }

    #[test]
    fn configured_stream_mode_shortcut_registers_and_reports_os_conflicts() {
        let bindings = ShortcutBindings {
            toggle_stream_mode: Some("Ctrl+Alt+S".to_owned()),
            ..ShortcutBindings::default()
        };
        let shortcut: Shortcut = "Ctrl+Alt+S".parse().unwrap();
        let runtime = ShortcutsRuntime::default();
        let backend = FakeHotkeyBackend::new(None);
        let state = apply_with(&runtime, &backend, bindings.clone());
        assert!(state.warnings.is_empty());
        assert_eq!(
            runtime.inner.lock().unwrap().registered.get(&shortcut.id()),
            Some(&ShortcutAction::ToggleStreamMode)
        );
        let failing = FakeHotkeyBackend::new(Some(shortcut));
        let state = apply_with(&runtime, &failing, bindings);
        assert!(state.warnings.contains_key("toggle_stream_mode"));
        assert!(
            !runtime
                .inner
                .lock()
                .unwrap()
                .registered
                .contains_key(&shortcut.id())
        );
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
            Some(&ShortcutAction::HoldFx)
        );
    }

    #[test]
    fn press_actions_and_hold_fx_ignore_repeats_and_trigger_properly() {
        let runtime = ShortcutsRuntime::default();
        let service = Mutex::new(AudioService::new());

        // Start with FX off so hold_fx press turns it on.
        service.lock().unwrap().set_fx_enabled(false).unwrap();

        // Hold FX press -> enables FX.
        let first_press = execute_action(
            &runtime,
            &service,
            ShortcutAction::HoldFx,
            ShortcutState::Pressed,
        );
        assert!(first_press.unwrap().fx_enabled);

        // Repeat press while held -> ignored (returns None).
        let repeat_press = execute_action(
            &runtime,
            &service,
            ShortcutAction::HoldFx,
            ShortcutState::Pressed,
        );
        assert!(repeat_press.is_none());
        assert!(service.lock().unwrap().param_values().fx_enabled);

        // Release -> disables FX.
        let release = execute_action(
            &runtime,
            &service,
            ShortcutAction::HoldFx,
            ShortcutState::Released,
        );
        assert!(!release.unwrap().fx_enabled);

        // Stray release without prior press -> ignored.
        let stray_release = execute_action(
            &runtime,
            &service,
            ShortcutAction::HoldFx,
            ShortcutState::Released,
        );
        assert!(stray_release.is_none());

        // Toggle FX flips state on Press only.
        assert!(
            execute_action(
                &runtime,
                &service,
                ShortcutAction::ToggleFx,
                ShortcutState::Released,
            )
            .is_none()
        );
        let toggled_on = execute_action(
            &runtime,
            &service,
            ShortcutAction::ToggleFx,
            ShortcutState::Pressed,
        )
        .unwrap();
        assert!(toggled_on.fx_enabled);

        // Next / prev character work on Press only.
        let next = execute_action(
            &runtime,
            &service,
            ShortcutAction::NextCharacter,
            ShortcutState::Pressed,
        )
        .unwrap();
        assert_eq!(next.character.as_deref(), Some("high"));
        assert!(
            execute_action(
                &runtime,
                &service,
                ShortcutAction::PrevCharacter,
                ShortcutState::Released,
            )
            .is_none()
        );
        let prev = execute_action(
            &runtime,
            &service,
            ShortcutAction::PrevCharacter,
            ShortcutState::Pressed,
        )
        .unwrap();
        assert_eq!(prev.character.as_deref(), Some("none"));
    }

    #[test]
    fn hold_fx_when_already_enabled_changes_nothing_on_press_or_release() {
        let runtime = ShortcutsRuntime::default();
        let service = Mutex::new(AudioService::new());
        assert!(service.lock().unwrap().param_values().fx_enabled);

        let press = |state| execute_action(&runtime, &service, ShortcutAction::HoldFx, state);
        assert!(press(ShortcutState::Pressed).is_none());
        // Key repeat while held is ignored.
        assert!(press(ShortcutState::Pressed).is_none());
        // Releasing restores the state before the press: FX were on, so they stay on.
        assert!(press(ShortcutState::Released).is_none());
        assert!(service.lock().unwrap().param_values().fx_enabled);
        assert_eq!(runtime.hold_fx.load(Ordering::Acquire), HOLD_IDLE);
    }

    #[test]
    fn hold_fx_release_restores_on_even_if_fx_were_toggled_off_during_the_hold() {
        let runtime = ShortcutsRuntime::default();
        let service = Mutex::new(AudioService::new());
        let press = |action, state| execute_action(&runtime, &service, action, state);

        press(ShortcutAction::HoldFx, ShortcutState::Pressed);
        let toggled = press(ShortcutAction::ToggleFx, ShortcutState::Pressed).unwrap();
        assert!(!toggled.fx_enabled);
        let released = press(ShortcutAction::HoldFx, ShortcutState::Released).unwrap();
        assert!(released.fx_enabled);
    }

    #[test]
    fn ending_a_hold_in_progress_restores_fx_that_were_off() {
        let runtime = ShortcutsRuntime::default();
        let service = Mutex::new(AudioService::new());
        service.lock().unwrap().set_fx_enabled(false).unwrap();

        let pressed = execute_action(
            &runtime,
            &service,
            ShortcutAction::HoldFx,
            ShortcutState::Pressed,
        )
        .unwrap();
        assert!(pressed.fx_enabled);

        // What re-applying the bindings does while the key is down.
        let restored = end_hold_fx(&runtime, &mut service.lock().unwrap()).unwrap();
        assert!(!restored.fx_enabled);
        assert!(end_hold_fx(&runtime, &mut service.lock().unwrap()).is_none());
        // The release that never arrives (or arrives late) is ignored.
        assert!(
            execute_action(
                &runtime,
                &service,
                ShortcutAction::HoldFx,
                ShortcutState::Released,
            )
            .is_none()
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
        assert_eq!(inner.registered.len(), 4, "the four actions are unchanged");
        let first: Shortcut = "Ctrl+Alt+1".parse().unwrap();
        assert_eq!(
            inner.sounds.get(&first.id()).map(String::as_str),
            Some("snd-1")
        );
        assert_eq!(inner.sounds.len(), 1);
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
        assert!(runtime.inner.lock().unwrap().sounds.is_empty());
    }

    #[test]
    fn a_sound_hotkey_fires_on_press_only_and_ignores_key_repeat() {
        let runtime = ShortcutsRuntime::default();
        let service = Mutex::new(AudioService::new());
        // The sound does not exist, so every real trigger reports an error we can count.
        let press = |state| execute_sound(&runtime, &service, 7, "snd-404", state);

        assert_eq!(
            press(ShortcutState::Pressed).unwrap_err().code(),
            "audio.sound_not_found"
        );
        assert!(
            press(ShortcutState::Pressed).is_ok(),
            "key repeat is ignored"
        );
        assert!(press(ShortcutState::Released).is_ok());
        assert_eq!(
            press(ShortcutState::Pressed).unwrap_err().code(),
            "audio.sound_not_found"
        );
    }

    #[test]
    fn registering_again_forgets_held_sound_hotkeys() {
        let runtime = ShortcutsRuntime::default();
        let backend = FakeHotkeyBackend::new(None);
        runtime.inner.lock().unwrap().held_sounds.insert(7);
        apply_with_sounds(&runtime, &backend, ShortcutBindings::default(), &[]);
        assert!(runtime.inner.lock().unwrap().held_sounds.is_empty());
    }
}

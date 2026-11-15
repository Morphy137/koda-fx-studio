//! Global shortcut registration and dispatch via `tauri-plugin-global-shortcut`.
//!
//! Persisted bindings live in `fs-core-service` (`ShortcutBindings`). This module translates
//! those accelerator strings into OS global hotkeys, records per-action warnings when parsing
//! or OS registration fails without aborting startup or saving, and emits `shortcuts://changed`
//! / `audio://params` when bindings change or hotkeys fire.

use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};

use fs_core_service::{AudioService, ParamValues, ServiceError, ShortcutBindings};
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
}

impl ShortcutAction {
    const fn key(self) -> &'static str {
        match self {
            Self::NextCharacter => "next_character",
            Self::PrevCharacter => "prev_character",
            Self::ToggleFx => "toggle_fx",
            Self::HoldFx => "hold_fx",
        }
    }
}

/// Configured shortcut bindings paired with per-action registration warnings.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct ShortcutsState {
    pub bindings: ShortcutBindings,
    pub warnings: BTreeMap<String, String>,
}

/// Managed runtime state tracking currently registered global hotkey IDs, warnings, and
/// whether the hold-to-enable FX shortcut is currently held down.
#[derive(Default)]
pub struct ShortcutsRuntime {
    inner: Mutex<RuntimeInner>,
    hold_fx_active: AtomicBool,
}

#[derive(Default)]
struct RuntimeInner {
    registered: HashMap<u32, ShortcutAction>,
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

fn binding_entries(bindings: &ShortcutBindings) -> [(ShortcutAction, Option<&str>); 4] {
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
    ]
}

fn apply_with(
    runtime: &ShortcutsRuntime,
    backend: &dyn HotkeyBackend,
    bindings: ShortcutBindings,
) -> ShortcutsState {
    let mut inner = runtime.inner.lock().unwrap_or_else(PoisonError::into_inner);
    runtime.hold_fx_active.store(false, Ordering::Release);
    if let Err(err) = backend.unregister_all() {
        eprintln!("could not unregister existing global shortcuts: {err}");
    }
    inner.registered.clear();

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
    let backend = TauriHotkeyBackend(app);
    apply_with(&runtime, &backend, bindings)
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
        runtime.hold_fx_active.store(false, Ordering::Release);
        runtime
            .inner
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .registered
            .clear();
    }
    let _ = app.global_shortcut().unregister_all();
}

/// Handles global shortcut press/release events from `tauri-plugin-global-shortcut`.
pub fn handle_event(app: &AppHandle, shortcut: &Shortcut, event: ShortcutEvent) {
    let Some(runtime) = app.try_state::<ShortcutsRuntime>() else {
        return;
    };
    let action = {
        let inner = runtime.inner.lock().unwrap_or_else(PoisonError::into_inner);
        inner.registered.get(&shortcut.id()).copied()
    };
    let Some(action) = action else {
        return;
    };
    let Some(service) = app.try_state::<Mutex<AudioService>>() else {
        return;
    };
    if let Some(values) = execute_action(&runtime, &service, action, event.state) {
        emit_params(app, &values);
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
            // Ignore OS key-repeat events while the hold-FX hotkey is already held down.
            if runtime.hold_fx_active.swap(true, Ordering::AcqRel) {
                return None;
            }
            let mut guard = audio::lock(service);
            if guard.param_values().fx_enabled {
                return None;
            }
            let values = report_if_err(action, guard.set_fx_enabled(true));
            if values.is_none() {
                runtime.hold_fx_active.store(false, Ordering::Release);
            }
            values
        }
        (ShortcutAction::HoldFx, ShortcutState::Released) => {
            if !runtime.hold_fx_active.swap(false, Ordering::AcqRel) {
                return None;
            }
            report_if_err(action, audio::lock(service).set_fx_enabled(false))
        }
        _ => None,
    }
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
        assert_eq!(next.character.as_deref(), Some("chipmunk"));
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
    fn hold_fx_when_already_enabled_avoids_redundant_press_and_disables_on_release() {
        let runtime = ShortcutsRuntime::default();
        let service = Mutex::new(AudioService::new());
        assert!(service.lock().unwrap().param_values().fx_enabled);

        assert!(
            execute_action(
                &runtime,
                &service,
                ShortcutAction::HoldFx,
                ShortcutState::Pressed,
            )
            .is_none()
        );
        let released = execute_action(
            &runtime,
            &service,
            ShortcutAction::HoldFx,
            ShortcutState::Released,
        )
        .unwrap();
        assert!(!released.fx_enabled);
    }

    #[test]
    fn reapplying_shortcuts_clears_prior_warnings_and_resets_held_flag() {
        let runtime = ShortcutsRuntime::default();
        let conflicting: Shortcut = "Ctrl+Shift+F9".parse().unwrap();
        let failing_backend = FakeHotkeyBackend::new(Some(conflicting));

        let with_warning = apply_with(&runtime, &failing_backend, ShortcutBindings::default());
        assert!(with_warning.warnings.contains_key("prev_character"));

        runtime.hold_fx_active.store(true, Ordering::Release);
        let clean_backend = FakeHotkeyBackend::new(None);
        let cleared = apply_with(&runtime, &clean_backend, ShortcutBindings::default());

        assert!(cleared.warnings.is_empty());
        assert!(!runtime.hold_fx_active.load(Ordering::Acquire));

        let json = serde_json::to_value(&with_warning).unwrap();
        assert!(json["bindings"]["next_character"].is_string());
        assert!(json["warnings"]["prev_character"].is_string());
    }
}

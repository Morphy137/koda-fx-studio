//! The application-level audio API: owns the engine, the chain handles and the settings.

use std::collections::BTreeMap;
use std::path::Path;
use std::time::{Duration, Instant, SystemTime};

use fs_audio_engine::{
    ENGINE_SAMPLE_RATE, Engine, EngineEvent, EngineState, PostChainConfig, list_devices,
};
use fs_dsp::eq::ParametricEq;
use serde_json::{Map, Value};

use crate::autosave::AutosaveTracker;
use crate::behavior::{BehaviorPatch, BehaviorSettings};
use crate::chain::{ChainHandles, build_default_chain};
use crate::chain_order::ChainOrder;
use crate::characters::{self, CharacterEntry, NONE_ID};
use crate::diagnostics::{GlitchWatch, ReportData, ReportDevice, glitch_total, render_report};
use crate::echo_reference::EchoReference;
use crate::error::ServiceError;
use crate::impulse_response::{IR_DIR_NAME, IR_PARAM_ID, ImpulseResponses};
use crate::last_session::{LastSession, WindowGeometry};
use crate::locale;
use crate::modules::{
    GATE, GATE_THRESHOLD_PARAM_ID, INPUT_GAIN_PARAM_ID, eq_band_settings, is_fx_param,
};
use crate::params::{ENABLED_PARAM_NAME, ParamDescriptor, ParamValue, ParamValues};
use crate::presets::{self, PresetEntry, PresetKind};
use crate::recovery::{EngineRecovery, RecoveryStatus};
use crate::registry::{ParamMap, registry};
use crate::settings::{AudioSettings, clamp_input_gain_db, clamp_monitor_gain_db};
use crate::shortcuts::ShortcutBindings;
use crate::snapshot::{AudioDevice, AudioEvent, AudioSnapshot};
use crate::soundboard::{LIBRARY_FILE_NAME, Soundboard, load_library};
use crate::soundboard_audio::{SoundboardAudio, SoundboardSource};
use crate::storage::factory_characters::FactoryCharacterStore;
use crate::storage::factory_presets::FactoryPresetStore;
use crate::storage::preset_file::{PresetFile, normalize_name};
use crate::storage::settings_file::SettingsFile;
use crate::storage::timestamp::iso8601_utc;
use crate::storage::user_characters::{
    UserCharacterInfo, UserCharacterStore, is_user_character_id,
};
use crate::storage::user_presets::{
    UserPresetInfo, UserPresetStore, export_preset_file, is_user_preset_id,
};
use crate::storage::{PendingSave, SettingsStore, StorageNotice};
use crate::stream_safe::{Monitoring, StreamMode};
use crate::ui_prefs::{self, LOCALE_KEY};
use crate::visual::VisualFrame;

mod impulse_response_api;
mod soundboard_api;

/// Time the audio thread is given to publish the threshold after a "learn silence" run ends
/// (it applies the result at the start of its next block, a few milliseconds later).
const GATE_LEARN_SETTLE: Duration = Duration::from_millis(100);
/// Most frequencies one `eq_response` call evaluates; extra ones are ignored.
const MAX_EQ_RESPONSE_POINTS: usize = 4_096;
/// Language of the names given to exported factory presets.
const FACTORY_EXPORT_LOCALE: &str = "en";

/// A running engine together with the handles that control its chain.
struct Session {
    engine: Engine,
    handles: ChainHandles,
    /// What the PC plays (minus this app), the echo canceller's reference.
    echo_reference: EchoReference,
}

/// Where the settings and the user presets live (the soundboard library has its own file,
/// owned by [`Soundboard`]).
struct Storage {
    settings: SettingsStore,
    presets: UserPresetStore,
    factory_presets: FactoryPresetStore,
    characters: UserCharacterStore,
    factory_characters: FactoryCharacterStore,
}

/// What the tray menu depends on, cheap to compute and to compare.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TraySummary {
    pub running: bool,
    pub muted: bool,
    /// Stream mode (session-only monitoring mute) is on.
    pub stream_mode: bool,
    /// The active preset (factory id or `user:<slug>`).
    pub preset: Option<String>,
    /// `en` or `es`, from the UI preferences.
    pub locale: &'static str,
    /// Changes whenever a user preset is added, renamed or deleted.
    pub presets_revision: u64,
}

/// Audio control for the whole application. Not real-time: use it from control code only.
///
/// A service made with [`AudioService::new`] keeps everything in memory; one made with
/// [`AudioService::open`] also persists the settings and the user presets in a data directory.
#[derive(Default)]
pub struct AudioService {
    settings: AudioSettings,
    chain_order: ChainOrder,
    behavior: BehaviorSettings,
    shortcuts: ShortcutBindings,
    ui_prefs: Map<String, Value>,
    last_session: LastSession,
    /// The software mute. Deliberately not persisted: a mute that survives a restart is the
    /// classic "why can nobody hear me" trap, so the application always starts unmuted.
    muted: bool,
    /// Session-only monitor overlay; settings and mix remain the user's intended values.
    stream_mode: Option<StreamMode>,
    visualizer_enabled: bool,
    session: Option<Session>,
    /// Set when parameter values changed by something other than a `set_param` call that
    /// returned to its caller (preset applied, gate learning finished).
    params_changed: bool,
    /// When "learn silence" ended, until its result has been read back.
    gate_learn_finished_at: Option<Instant>,
    storage: Option<Storage>,
    autosave: AutosaveTracker,
    /// The `fx_*` values the active character has saved, to tell whether the chain was edited.
    /// `None` until needed and after anything that may change them.
    character_baseline: Option<ParamMap>,
    /// The voice-chain values and module order the active preset has saved, to tell whether the
    /// chain was edited. `None` until needed and after anything that may change them.
    preset_baseline: Option<(ParamMap, ChainOrder)>,
    presets_revision: u64,
    /// The soundboard player controller and mix settings; they outlive engine sessions.
    soundboard_audio: SoundboardAudio,
    /// The library of sound files, their loading and their persistence.
    soundboard: Soundboard,
    /// The user's impulse responses for the convolution reverb.
    impulse_responses: ImpulseResponses,
    /// Rebuilds the engine when it dies beyond what its own supervisor can recover from.
    recovery: EngineRecovery,
    /// Turns the engine's glitch counters into occasional log lines.
    glitch_watch: GlitchWatch,
}

impl AudioService {
    /// A service without a data directory: nothing is saved or loaded.
    pub fn new() -> Self {
        Self::default()
    }

    /// A service that loads its state from `data_dir` (settings, order, behaviour and UI
    /// preferences; the user presets are read on demand) and saves changes there. A damaged
    /// settings file is set aside and defaults are used; the notices say so.
    pub fn open(data_dir: &Path) -> (Self, Vec<StorageNotice>) {
        let settings_store = SettingsStore::new(data_dir);
        let loaded = settings_store.load(SystemTime::now());
        let SettingsFile {
            audio,
            chain_order,
            behavior,
            shortcuts,
            ui,
            last_session,
        } = loaded.file;
        let mut service = Self::default();
        service.settings = audio;
        service.chain_order = chain_order;
        service.behavior = behavior;
        service.shortcuts = shortcuts;
        service.ui_prefs = ui;
        service.last_session = last_session;
        service.storage = Some(Storage {
            settings: settings_store,
            presets: UserPresetStore::new(data_dir),
            factory_presets: FactoryPresetStore::new(data_dir),
            characters: UserCharacterStore::new(data_dir),
            factory_characters: FactoryCharacterStore::new(data_dir),
        });
        service.impulse_responses = ImpulseResponses::open(data_dir.join(IR_DIR_NAME));
        service.load_active_preset();
        service.load_active_character();
        let mut notices = loaded.notices;
        let (library, library_notice) =
            load_library(&data_dir.join(LIBRARY_FILE_NAME), SystemTime::now());
        notices.extend(library_notice);
        service.soundboard_audio.mix = library.mix.to_config();
        service.soundboard = Soundboard::open(
            data_dir.join(LIBRARY_FILE_NAME),
            library,
            &service.shortcuts,
        );
        (service, notices)
    }

    /// Lists the active audio endpoints. It takes no `&self` so that callers can enumerate,
    /// which is slow, without holding the service lock.
    pub fn list_devices() -> Result<Vec<AudioDevice>, ServiceError> {
        Ok(list_devices()?)
    }

    pub fn is_running(&self) -> bool {
        self.session.is_some()
    }

    pub fn settings(&self) -> AudioSettings {
        self.settings.clone()
    }

    /// Starts the engine with the current settings and chain order. Does nothing when already
    /// running. Remembered as the engine state to resume at the next launch.
    pub fn start(&mut self) -> Result<(), ServiceError> {
        self.start_session()?;
        self.record_engine_running(true);
        Ok(())
    }

    /// Stops the engine and cancels any pending rebuild. Does nothing when not running.
    /// Remembered as the engine state to resume at the next launch.
    pub fn stop(&mut self) {
        self.recovery.cancel();
        self.stop_session();
        self.record_engine_running(false);
    }

    /// Stops the engine because the application is closing: the engine state of the session is
    /// kept for the next launch.
    pub fn shut_down(&mut self) {
        self.recovery.cancel();
        self.stop_session();
    }

    /// Whether the engine should start now that the application launched, from the behaviour
    /// settings and the engine state the last session ended with.
    pub fn should_start_engine_on_launch(&self) -> bool {
        self.behavior
            .should_start_engine(self.last_session.engine_running)
    }

    /// The main window's bounds when the application last ran, if known and plausible.
    pub fn last_window_geometry(&self) -> Option<WindowGeometry> {
        self.last_session.window
    }

    /// Records the main window's bounds; implausible values (a minimised window) are ignored.
    pub fn record_window_geometry(&mut self, geometry: WindowGeometry) {
        if geometry.is_plausible() && self.last_session.window != Some(geometry) {
            self.last_session.window = Some(geometry);
            self.touch();
        }
    }

    fn record_engine_running(&mut self, running: bool) {
        if self.last_session.engine_running != Some(running) {
            self.last_session.engine_running = Some(running);
            self.touch();
        }
    }

    fn start_session(&mut self) -> Result<(), ServiceError> {
        if self.session.is_some() {
            return Ok(());
        }
        if let Err(error) = self.open_session() {
            tracing::warn!(%error, "cannot start the audio engine");
            return Err(error);
        }
        tracing::info!("audio engine started");
        self.recovery.engine_started(Instant::now());
        Ok(())
    }

    fn open_session(&mut self) -> Result<(), ServiceError> {
        let (chain, mut handles) = build_default_chain(&self.settings, &self.chain_order)?;
        handles.set_muted(self.muted);
        handles.set_visualizer_enabled(self.visualizer_enabled);
        let ir_kernel = self.selected_impulse_response_kernel();
        handles.set_impulse_response(ir_kernel);
        let source = SoundboardSource::new(self.soundboard_audio.controller.attach_player());
        let mut config = self.settings.to_engine_config();
        config.monitor_enabled = self.effective_monitoring().voice;
        let engine = Engine::start_with_source(config, Box::new(chain), Some(Box::new(source)))?;
        engine.set_post_chain_config(self.effective_soundboard_mix());
        engine.set_feedback_auto_duck(self.settings.feedback_auto_duck);
        engine.set_software_muted(self.muted);
        engine.set_silence_source_when_muted(self.behavior.silence_soundboard_when_muted);
        let echo_reference = EchoReference::start(handles.take_echo_reference());
        self.session = Some(Session {
            engine,
            handles,
            echo_reference,
        });
        Ok(())
    }

    fn stop_session(&mut self) {
        self.gate_learn_finished_at = None;
        self.glitch_watch.reset();
        if let Some(session) = self.session.take() {
            session.engine.stop();
            session.echo_reference.stop();
            tracing::info!("audio engine stopped");
        }
    }

    /// Watches for an engine that died beyond what its own supervisor recovers from (its
    /// supervisor thread ended, or the processor was lost) and rebuilds it with backoff. Call it
    /// periodically from a control thread.
    pub fn supervise_engine(&mut self) {
        self.supervise_engine_at(Instant::now());
    }

    fn supervise_engine_at(&mut self, now: Instant) {
        if let Some(session) = &self.session {
            let lost = if !session.engine.is_alive() {
                Some("the engine supervisor thread ended")
            } else if session.engine.state() == EngineState::Failed {
                Some("the audio processor was lost")
            } else {
                None
            };
            match lost {
                Some(reason) => {
                    self.stop_session();
                    self.recovery.engine_lost(reason, now);
                    let next = self.recovery.status(now);
                    tracing::error!(
                        reason,
                        retry_in_ms = next.map(|status| status.retry_in_ms),
                        "audio engine died; scheduling a rebuild"
                    );
                }
                None => {
                    self.recovery.observe_healthy(now);
                    self.watch_glitches(now);
                }
            }
            return;
        }
        if !self.recovery.is_due(now) {
            return;
        }
        let attempt = self.recovery.status(now).map(|status| status.attempt);
        match self.open_session() {
            Ok(()) => {
                self.recovery.engine_started(now);
                tracing::info!(attempt, "audio engine rebuilt");
            }
            Err(error) => {
                self.recovery.attempt_failed(now);
                tracing::warn!(
                    attempt,
                    %error,
                    retry_in_ms = self.recovery.status(now).map(|status| status.retry_in_ms),
                    "audio engine rebuild failed"
                );
            }
        }
    }

    fn watch_glitches(&mut self, now: Instant) {
        let Some(session) = &mut self.session else {
            return;
        };
        session.echo_reference.watch();
        if !self.glitch_watch.should_sample(now) {
            return;
        }
        let status = session.engine.observe_status();
        if let Some(count) = self.glitch_watch.observe(glitch_total(&status), now) {
            tracing::warn!(
                count,
                cable_underruns = status.cable_path.underruns,
                monitor_underruns = status.monitor_path.underruns,
                capture_discontinuities = status.capture_discontinuities,
                "audio glitches since the last report"
            );
        }
    }

    /// A plain-text report for troubleshooting: version, system, devices (names only), engine
    /// state and the `recent_errors` given (already redacted by the caller). Never sent anywhere.
    pub fn diagnostic_report(&self, recent_errors: Vec<String>) -> String {
        let devices = list_devices().unwrap_or_else(|error| {
            tracing::warn!(%error, "cannot list the devices for the diagnostic report");
            Vec::new()
        });
        let name_of = |id: &Option<String>| {
            id.as_ref().map(|id| {
                devices.iter().find(|device| &device.id == id).map_or_else(
                    || "(not connected)".to_owned(),
                    |device| device.name.clone(),
                )
            })
        };
        let data = ReportData {
            app_version: env!("CARGO_PKG_VERSION").to_owned(),
            os: os_description(),
            generated_at: iso8601_utc(SystemTime::now()),
            chosen_input: name_of(&self.settings.capture_device_id),
            chosen_monitor: name_of(&self.settings.monitor_device_id),
            devices: devices
                .iter()
                .map(|device| ReportDevice {
                    name: device.name.clone(),
                    flow: device.flow,
                    is_default: device.is_default,
                })
                .collect(),
            engine: self
                .session
                .as_ref()
                .map(|session| session.engine.observe_status()),
            recovery: self.recovery.status(Instant::now()),
            recoveries: self.recovery.recoveries(),
            recent_errors,
        };
        render_report(&data)
    }

    /// The pending engine rebuild, if the engine died and is about to be rebuilt.
    pub fn recovery_status(&self) -> Option<RecoveryStatus> {
        self.recovery.status(Instant::now())
    }

    /// Engines rebuilt since the application started.
    pub fn recoveries(&self) -> u32 {
        self.recovery.recoveries()
    }

    /// Replaces the device and monitor settings. Device changes restart a running engine;
    /// monitor changes apply live. An invalid device combination is refused before anything
    /// changes; if the restart itself fails, the engine stays stopped and the new settings are
    /// kept.
    ///
    /// The voice chain (`chain`, `preset`) is owned by the service and ignored here; change it
    /// with [`set_param`](Self::set_param) and [`apply_preset`](Self::apply_preset). For
    /// compatibility, an `input_gain_db` that differs from the current one is routed through
    /// `set_param`.
    pub fn apply_settings(
        &mut self,
        requested: AudioSettings,
    ) -> Result<AudioSettings, ServiceError> {
        let mut next = requested.sanitized();
        let requested_input_gain = (requested.input_gain_db != self.settings.input_gain_db)
            .then(|| clamp_input_gain_db(requested.input_gain_db));
        next.chain = self.settings.chain.clone();
        next.preset = self.settings.preset.clone();
        next.character = self.settings.character.clone();
        next.fx_enabled = self.settings.fx_enabled;
        next.input_gain_db = self.settings.input_gain_db;
        let restart = self.session.is_some() && self.settings.requires_restart(&next);
        if restart {
            next.to_engine_config().validate()?;
        }
        self.settings = next;
        self.sync_stream_intent();
        self.touch();
        if restart {
            self.recovery.cancel();
            self.stop_session();
            self.start_session()?;
        } else {
            self.push_live_settings();
        }
        if let Some(gain_db) = requested_input_gain {
            self.set_input_gain_db(gain_db)?;
        }
        Ok(self.settings())
    }

    /// Switches live monitoring on or off for the current session. Applied live, never persisted:
    /// the application always starts with monitoring off.
    pub fn set_monitor_enabled(&mut self, enabled: bool) {
        self.settings.monitor_enabled = enabled;
        self.sync_stream_intent();
        if let Some(session) = &self.session {
            session
                .engine
                .set_monitor_enabled(self.effective_monitoring().voice);
        }
    }

    /// Toggle the session-only monitoring overlay without changing saved preferences.
    pub fn toggle_stream_mode(&mut self) {
        let intended = self.intended_monitoring();
        let mode = self
            .stream_mode
            .get_or_insert_with(|| StreamMode::new(intended));
        mode.set_intended(intended);
        mode.set_active(!mode.is_active());
        self.push_live_settings();
        if let Some(session) = &self.session {
            session
                .engine
                .set_post_chain_config(self.effective_soundboard_mix());
        }
    }

    fn intended_monitoring(&self) -> Monitoring {
        Monitoring {
            voice: self.settings.monitor_enabled,
            soundboard: self.soundboard_audio.mix.monitor_enabled,
        }
    }

    fn sync_stream_intent(&mut self) {
        let intended = self.intended_monitoring();
        if let Some(mode) = &mut self.stream_mode {
            mode.set_intended(intended);
        }
    }

    fn effective_monitoring(&self) -> Monitoring {
        self.stream_mode
            .as_ref()
            .map_or_else(|| self.intended_monitoring(), StreamMode::effective)
    }

    fn effective_soundboard_mix(&self) -> PostChainConfig {
        let mut mix = self.soundboard_audio.mix;
        mix.monitor_enabled = self.effective_monitoring().soundboard;
        mix
    }

    /// Chooses whether detected feedback cuts the monitored voice by itself.
    pub fn set_feedback_auto_duck(&mut self, enabled: bool) {
        self.settings.feedback_auto_duck = enabled;
        self.touch();
        if let Some(session) = &self.session {
            session.engine.set_feedback_auto_duck(enabled);
        }
    }

    /// Dismisses the feedback warning and brings the monitored voice back.
    pub fn acknowledge_feedback(&self) {
        if let Some(session) = &self.session {
            session.engine.acknowledge_feedback();
        }
    }

    pub fn set_monitor_gain_db(&mut self, gain_db: f32) {
        self.settings.monitor_gain_db = clamp_monitor_gain_db(gain_db);
        self.touch();
        if let Some(session) = &self.session {
            session
                .engine
                .set_monitor_gain_db(self.settings.monitor_gain_db);
        }
    }

    /// Sets the input gain, clamped to its range (NaN becomes unity). A shortcut for
    /// `set_param("input_gain.gain_db", ..)`.
    pub fn set_input_gain_db(&mut self, gain_db: f32) -> Result<(), ServiceError> {
        self.set_param(
            INPUT_GAIN_PARAM_ID,
            ParamValue::Float(clamp_input_gain_db(gain_db)),
        )
        .map(|_| ())
    }

    /// Silences (or restores) everything sent to the virtual cable and the monitor, with a short
    /// ramp. Independent of the microphone's hardware mute, applied live, never persisted.
    pub fn set_muted(&mut self, muted: bool) {
        self.muted = muted;
        if let Some(session) = &self.session {
            session.handles.set_muted(muted);
            session.engine.set_software_muted(muted);
        }
    }

    pub fn is_muted(&self) -> bool {
        self.muted
    }

    /// Static metadata of every parameter, in chain order. Identical whether or not the engine
    /// runs.
    pub fn describe_params(&self) -> Vec<ParamDescriptor> {
        registry().descriptors().to_vec()
    }

    /// The current value of every parameter, with the active preset, character, FX switch, and module order.
    pub fn param_values(&mut self) -> ParamValues {
        self.settle_gate_learning();
        let character_modified = self.character_is_modified();
        let preset_modified = self.preset_is_modified();
        ParamValues {
            values: self.settings.chain.clone(),
            preset: self.settings.preset.clone(),
            preset_modified,
            character: self.settings.character.clone(),
            character_modified,
            fx_enabled: self.settings.fx_enabled,
            chain_order: self.chain_order.ids(),
        }
    }

    /// Sets one parameter. The id and the value's kind are validated, floats are clamped, and
    /// the value is applied live to the running chain (or stored for the next start). Returns
    /// the value that was stored. Changing a voice-chain parameter keeps the active preset, which
    /// then reads as modified; the same goes for an `fx_*` parameter and the active character.
    pub fn set_param(&mut self, id: &str, value: ParamValue) -> Result<ParamValue, ServiceError> {
        let (position, value) = registry().validate(id, &value)?;
        self.store_and_apply(position, value.clone())?;
        self.sync_input_gain_mirror();
        Ok(value)
    }

    /// Sets several parameters at once. Every entry is validated first: if any is invalid
    /// nothing changes.
    pub fn set_params(
        &mut self,
        batch: &BTreeMap<String, ParamValue>,
    ) -> Result<ParamValues, ServiceError> {
        let validated = batch
            .iter()
            .map(|(id, value)| registry().validate(id, value))
            .collect::<Result<Vec<_>, _>>()?;
        let result = validated
            .into_iter()
            .try_for_each(|(position, value)| self.store_and_apply(position, value).map(|_| ()));
        self.sync_input_gain_mirror();
        result?;
        Ok(self.param_values())
    }

    /// The order of the seven reorderable modules, first to last.
    pub fn chain_order(&self) -> Vec<String> {
        self.chain_order.ids()
    }

    /// Reorders the modules. `ids` must be a permutation of exactly the seven reorderable
    /// modules, otherwise nothing changes. Applied live without restarting the engine (a short
    /// glitch while the signal path changes is possible) and persisted. A change keeps the
    /// active preset, which then reads as modified.
    pub fn set_chain_order(&mut self, ids: &[String]) -> Result<ParamValues, ServiceError> {
        let order = ChainOrder::parse(ids)?;
        if order != self.chain_order {
            self.apply_order(order)?;
        }
        Ok(self.param_values())
    }

    /// The factory preset ids (names are localised by the UI). See [`presets`](Self::presets)
    /// for the full list including user presets.
    pub fn list_presets(&self) -> Vec<&'static str> {
        presets::list_presets()
    }

    /// Every preset the user can pick, in grid order: the built-in ones that were not deleted, in
    /// display order, then the ones the user saved, by name.
    pub fn presets(&self) -> Vec<PresetEntry> {
        let Some(storage) = &self.storage else {
            return presets::factory_entries();
        };
        let store = &storage.factory_presets;
        let hidden = store.hidden();
        let mut entries: Vec<PresetEntry> = presets::factory_entries()
            .into_iter()
            .filter(|entry| !hidden.contains(&entry.id))
            .map(|mut entry| {
                if let Some(file) = store.load(&entry.id) {
                    // A built-in is localised from its id until the user renames it.
                    entry.name = Some(file.name).filter(|name| *name != entry.id);
                    entry.overridden = true;
                }
                entry
            })
            .collect();
        entries.extend(storage.presets.list().into_iter().map(user_entry));
        entries
    }

    /// Applies a preset, factory (`natural`) or user (`user:my-voice`): every parameter except
    /// the input gain takes the preset's value (or its default) and the modules take the
    /// preset's order (the default order for factory presets), live when the engine runs. Flags
    /// a parameter change for the UI. Nothing changes when the preset is unknown or unreadable.
    pub fn apply_preset(&mut self, id: &str) -> Result<ParamValues, ServiceError> {
        let (values, order) = self.resolve_preset(id)?;
        self.apply_order(order)?;
        for (position, descriptor) in registry().descriptors().iter().enumerate() {
            if let Some(value) = values.get(&descriptor.id) {
                self.store_and_apply(position, value.clone())?;
            }
        }
        self.settings.preset = Some(id.to_owned());
        self.preset_baseline = None;
        self.sync_input_gain_mirror();
        self.params_changed = true;
        self.touch();
        Ok(self.param_values())
    }

    /// Saves the current chain values and module order as a new user preset called `name`, and
    /// makes it the active preset. The name must not be taken by another user preset.
    pub fn save_preset(&mut self, name: &str) -> Result<PresetEntry, ServiceError> {
        let created = self.presets_store("save the preset")?.create(
            name,
            &self.settings.chain,
            self.chain_order.clone(),
            SystemTime::now(),
        )?;
        self.presets_changed();
        self.settings.preset = Some(created.id.clone());
        self.preset_baseline = None;
        Ok(user_entry(created))
    }

    /// Cycles to the next visible preset (grid order, wrapping around).
    pub fn next_preset(&mut self) -> Result<ParamValues, ServiceError> {
        self.cycle_preset(1)
    }

    /// Cycles to the previous visible preset (wrapping from the first to the last).
    pub fn prev_preset(&mut self) -> Result<ParamValues, ServiceError> {
        self.cycle_preset(-1)
    }

    fn cycle_preset(&mut self, step: isize) -> Result<ParamValues, ServiceError> {
        let ids: Vec<String> = self.presets().into_iter().map(|entry| entry.id).collect();
        let Some(id) = cycle_id(&ids, self.settings.preset.as_deref(), step) else {
            return Ok(self.param_values());
        };
        self.apply_preset(&id)
    }

    /// Built-in character ids in display order (`"none"` first), deleted ones included.
    pub fn list_characters(&self) -> &'static [&'static str] {
        characters::list_characters()
    }

    /// Every character the user can pick, in grid order: the built-in ones that were not
    /// deleted, in display order, then the ones the user saved, by name.
    pub fn characters(&self) -> Vec<CharacterEntry> {
        let (overrides, hidden) = self
            .storage
            .as_ref()
            .map_or_else(Default::default, |storage| {
                let store = &storage.factory_characters;
                let overrides: BTreeMap<String, String> = characters::CHARACTER_IDS
                    .iter()
                    .filter_map(|id| store.load(id).map(|file| ((*id).to_owned(), file.name)))
                    .collect();
                (overrides, store.hidden())
            });
        let mut entries: Vec<CharacterEntry> = characters::CHARACTER_IDS
            .iter()
            .filter(|id| **id == NONE_ID || !hidden.contains(**id))
            .map(|id| {
                let custom = overrides.get(*id);
                CharacterEntry {
                    id: (*id).to_owned(),
                    kind: PresetKind::Factory,
                    // A built-in is localised from its id until the user renames it.
                    name: custom.filter(|name| name.as_str() != *id).cloned(),
                    overridden: custom.is_some(),
                }
            })
            .collect();
        if let Some(storage) = &self.storage {
            entries.extend(
                storage
                    .characters
                    .list()
                    .into_iter()
                    .map(user_character_entry),
            );
        }
        entries
    }

    /// Applies voice character `id` (built-in or user as `user:<slug>`) with its saved values:
    /// modifies only `fx_*` parameters, resetting the ones the character does not set to their
    /// defaults (`enabled = false`). Any unsaved edit is discarded. Leaves voice-chain
    /// parameters, `preset`, and `fx_enabled` untouched.
    pub fn apply_character(&mut self, id: &str) -> Result<ParamValues, ServiceError> {
        let resolved = self.resolve_character(id)?;
        for (position, descriptor) in registry().descriptors().iter().enumerate() {
            if is_fx_param(&descriptor.id)
                && let Some(value) = resolved.get(&descriptor.id)
            {
                self.store_and_apply(position, value.clone())?;
            }
        }
        self.settings.character = Some(id.to_owned());
        self.character_baseline = None;
        self.params_changed = true;
        self.touch();
        Ok(self.param_values())
    }

    /// Saves the current `fx_*` values as a new user character called `name` and makes it the
    /// active character. The name must not be taken by another user character.
    pub fn save_character(&mut self, name: &str) -> Result<CharacterEntry, ServiceError> {
        let created = self.characters_store("save the character")?.create(
            name,
            &self.settings.chain,
            SystemTime::now(),
        )?;
        self.characters_changed();
        self.settings.character = Some(created.id.clone());
        self.character_baseline = None;
        Ok(user_character_entry(created))
    }

    /// Overwrites the active character with the current `fx_*` values. A built-in is saved as an
    /// override of the factory values; the clean voice cannot be saved over.
    pub fn save_active_character(&mut self) -> Result<ParamValues, ServiceError> {
        let id = self
            .settings
            .character
            .clone()
            .unwrap_or_else(|| NONE_ID.to_owned());
        self.ensure_editable_character(&id)?;
        if characters::is_character(&id) {
            self.factory_store("save the character")?.save(
                &id,
                None,
                &self.settings.chain,
                SystemTime::now(),
            )?;
        } else {
            self.characters_store("save the character")?
                .overwrite(&id, &self.settings.chain)?;
        }
        self.characters_changed();
        self.character_baseline = None;
        Ok(self.param_values())
    }

    /// Changes the display name of character `id` (the id stays). Renaming a built-in saves it
    /// as an override that keeps its values.
    pub fn rename_character(
        &mut self,
        id: &str,
        name: &str,
    ) -> Result<CharacterEntry, ServiceError> {
        self.ensure_editable_character(id)?;
        if characters::is_character(id) {
            return self.rename_factory_character(id, name);
        }
        let renamed = self
            .characters_store("rename the character")?
            .rename(id, name)?;
        self.characters_changed();
        Ok(user_character_entry(renamed))
    }

    fn rename_factory_character(
        &mut self,
        id: &str,
        name: &str,
    ) -> Result<CharacterEntry, ServiceError> {
        let name = normalize_name(name).ok_or(ServiceError::InvalidPresetName)?;
        self.characters_store("rename the character")?
            .ensure_name_is_free(&name, None)?;
        let values = self.saved_character_values(id)?;
        let file = self.factory_store("rename the character")?.save(
            id,
            Some(&name),
            &values,
            SystemTime::now(),
        )?;
        self.characters_changed();
        Ok(CharacterEntry {
            id: id.to_owned(),
            kind: PresetKind::Factory,
            name: Some(file.name),
            overridden: true,
        })
    }

    /// Deletes character `id`. A built-in is hidden rather than removed, and can come back with
    /// [`restore_factory_characters`](Self::restore_factory_characters). If it was the active
    /// character, the clean voice takes over.
    pub fn delete_character(&mut self, id: &str) -> Result<ParamValues, ServiceError> {
        self.ensure_editable_character(id)?;
        if characters::is_character(id) {
            self.factory_store("delete the character")?.hide(id)?;
        } else {
            self.characters_store("delete the character")?.delete(id)?;
        }
        self.characters_changed();
        if self.settings.character.as_deref() == Some(id) {
            return self.apply_character(NONE_ID);
        }
        Ok(self.param_values())
    }

    /// Removes every override of the built-in characters and brings the deleted ones back. User
    /// characters are untouched. A built-in that is active is applied again with its factory
    /// values, discarding unsaved edits.
    pub fn restore_factory_characters(&mut self) -> Result<ParamValues, ServiceError> {
        self.factory_store("restore the characters")?
            .restore_all()?;
        self.characters_changed();
        match self.settings.character.clone() {
            Some(id) if characters::is_character(&id) => self.apply_character(&id),
            _ => {
                self.character_baseline = None;
                Ok(self.param_values())
            }
        }
    }

    /// Cycles to the next visible character (grid order, wrapping back to `"none"`).
    pub fn next_character(&mut self) -> Result<ParamValues, ServiceError> {
        self.cycle_character(1)
    }

    /// Cycles to the previous visible character (wrapping from `"none"` to the last one).
    pub fn prev_character(&mut self) -> Result<ParamValues, ServiceError> {
        self.cycle_character(-1)
    }

    fn cycle_character(&mut self, step: isize) -> Result<ParamValues, ServiceError> {
        let ids: Vec<String> = self
            .characters()
            .into_iter()
            .map(|entry| entry.id)
            .collect();
        let Some(id) = cycle_id(&ids, self.settings.character.as_deref(), step) else {
            return Ok(self.param_values());
        };
        self.apply_character(&id)
    }

    /// Applies voice character `character_id`, or switches back to `"none"` when it is already
    /// active (except `"none"` itself).
    pub fn toggle_character(&mut self, character_id: &str) -> Result<ParamValues, ServiceError> {
        let target = if self.settings.character.as_deref() == Some(character_id)
            && character_id != NONE_ID
        {
            NONE_ID
        } else {
            character_id
        };
        self.apply_character(target)
    }

    /// Toggles `<module_id>.enabled` for any disableable voice or FX module and returns the updated
    /// parameter values.
    pub fn toggle_module(&mut self, module_id: &str) -> Result<ParamValues, ServiceError> {
        let param_id = format!("{module_id}.{ENABLED_PARAM_NAME}");
        if module_id.contains('.') {
            return Err(ServiceError::UnknownParam(param_id));
        }
        let position = registry().position(&param_id)?;
        let current = self
            .settings
            .chain
            .get(&param_id)
            .and_then(ParamValue::as_bool)
            .unwrap_or_else(|| {
                registry().descriptors()[position]
                    .default
                    .as_bool()
                    .unwrap_or(false)
            });
        self.store_and_apply(position, ParamValue::Bool(!current))?;
        self.params_changed = true;
        Ok(self.param_values())
    }

    /// Switches the master FX bypass without modifying any `<fx_*>.enabled` parameters or the
    /// active character. Uses smooth DSP bypass crossfades when live.
    pub fn set_fx_enabled(&mut self, enabled: bool) -> Result<ParamValues, ServiceError> {
        if self.settings.fx_enabled != enabled {
            if let Some(session) = &mut self.session {
                session
                    .handles
                    .set_fx_enabled(enabled, &self.settings.chain)?;
            }
            self.settings.fx_enabled = enabled;
            self.params_changed = true;
            self.touch();
        }
        Ok(self.param_values())
    }

    /// Triggers the radio PTT start chime on the running audio chain (no-op when stopped).
    pub fn trigger_radio_ptt_start(&self) {
        if let Some(session) = &self.session {
            session.handles.trigger_radio_ptt_start();
        }
    }

    /// Triggers the radio PTT release chime on the running audio chain (no-op when stopped).
    pub fn trigger_radio_ptt_end(&self) {
        if let Some(session) = &self.session {
            session.handles.trigger_radio_ptt_end();
        }
    }

    /// Presses the censor bleep hold on the running audio chain (no-op when stopped).
    pub fn trigger_bleep_start(&self) {
        if let Some(session) = &self.session {
            session.handles.trigger_bleep_start();
        }
    }

    /// Releases the censor bleep hold on the running audio chain (no-op when stopped).
    pub fn trigger_bleep_end(&self) {
        if let Some(session) = &self.session {
            session.handles.trigger_bleep_end();
        }
    }

    /// True if the active voice chain parameters (ignoring input gain and `fx_*`) and order
    /// still match preset `id`.
    pub fn preset_matches(&self, id: &str) -> Result<bool, ServiceError> {
        let (expected, order) = self.resolve_preset(id)?;
        Ok(self.chain_order == order && presets::preset_matches(&expected, &self.settings.chain))
    }

    /// Persisted global shortcut bindings.
    pub fn shortcuts(&self) -> &ShortcutBindings {
        &self.shortcuts
    }

    /// Validates, stores, and schedules persistence for updated global shortcut bindings.
    pub fn set_shortcuts(
        &mut self,
        shortcuts: ShortcutBindings,
    ) -> Result<ShortcutBindings, ServiceError> {
        let validated = shortcuts.validated()?;
        self.ensure_no_sound_uses(&validated)?;
        if self.shortcuts != validated {
            self.shortcuts = validated;
            self.touch();
        }
        Ok(self.shortcuts.clone())
    }

    /// Resets global shortcut bindings to defaults and schedules persistence.
    pub fn reset_shortcuts(&mut self) -> Result<ShortcutBindings, ServiceError> {
        self.set_shortcuts(ShortcutBindings::default())
    }

    /// Replaces the values and order of preset `id` with the current ones and makes it the active
    /// preset. Its name stays. A built-in is saved as an override of the factory values.
    pub fn overwrite_preset(&mut self, id: &str) -> Result<PresetEntry, ServiceError> {
        self.ensure_known_preset(id)?;
        let entry = if presets::is_preset(id) {
            self.resolve_preset(id)?;
            let file = self.factory_presets_store("save the preset")?.save(
                id,
                None,
                &self.settings.chain,
                self.chain_order.clone(),
                SystemTime::now(),
            )?;
            factory_entry(id, &file.name)
        } else {
            let updated = self.presets_store("save the preset")?.overwrite(
                id,
                &self.settings.chain,
                self.chain_order.clone(),
            )?;
            user_entry(updated)
        };
        self.presets_changed();
        self.settings.preset = Some(id.to_owned());
        self.preset_baseline = None;
        Ok(entry)
    }

    /// Changes the display name of preset `id` (the id stays). Renaming a built-in saves it as an
    /// override that keeps its saved values.
    pub fn rename_preset(&mut self, id: &str, name: &str) -> Result<PresetEntry, ServiceError> {
        self.ensure_known_preset(id)?;
        if presets::is_preset(id) {
            return self.rename_factory_preset(id, name);
        }
        let renamed = self.presets_store("rename the preset")?.rename(id, name)?;
        self.presets_changed();
        Ok(user_entry(renamed))
    }

    fn rename_factory_preset(&mut self, id: &str, name: &str) -> Result<PresetEntry, ServiceError> {
        let name = normalize_name(name).ok_or(ServiceError::InvalidPresetName)?;
        self.presets_store("rename the preset")?
            .ensure_name_is_free(&name, None)?;
        let (values, order) = self.resolve_preset(id)?;
        let file = self.factory_presets_store("rename the preset")?.save(
            id,
            Some(&name),
            &values,
            order,
            SystemTime::now(),
        )?;
        self.presets_changed();
        Ok(factory_entry(id, &file.name))
    }

    /// Deletes preset `id`. A built-in is hidden rather than removed, and can come back with
    /// [`restore_factory_presets`](Self::restore_factory_presets). If it was the active preset,
    /// the chain keeps its values but no preset is active any more.
    pub fn delete_preset(&mut self, id: &str) -> Result<(), ServiceError> {
        self.ensure_known_preset(id)?;
        if presets::is_preset(id) {
            self.factory_presets_store("delete the preset")?.hide(id)?;
        } else {
            self.presets_store("delete the preset")?.delete(id)?;
        }
        self.presets_changed();
        if self.settings.preset.as_deref() == Some(id) {
            self.settings.preset = None;
            self.preset_baseline = None;
        }
        Ok(())
    }

    /// Removes every override of the built-in presets and brings the deleted ones back. User
    /// presets are untouched. A built-in that is active is applied again with its factory values,
    /// discarding unsaved edits.
    pub fn restore_factory_presets(&mut self) -> Result<ParamValues, ServiceError> {
        self.factory_presets_store("restore the presets")?
            .restore_all()?;
        self.presets_changed();
        match self.settings.preset.clone() {
            Some(id) if presets::is_preset(&id) => self.apply_preset(&id),
            _ => {
                self.preset_baseline = None;
                Ok(self.param_values())
            }
        }
    }

    /// Writes preset `id` (factory or user) to `destination`, a path the user chose.
    pub fn export_preset(&self, id: &str, destination: &Path) -> Result<(), ServiceError> {
        let preset = if presets::is_preset(id) {
            let (values, order) = self.resolve_preset(id)?;
            let name = self
                .storage
                .as_ref()
                .and_then(|storage| storage.factory_presets.load(id))
                .map_or_else(
                    || locale::translate(FACTORY_EXPORT_LOCALE, &format!("audio.preset.{id}")),
                    |file| file.name,
                );
            PresetFile::new(name, iso8601_utc(SystemTime::now()), &values, order)
        } else {
            self.presets_store("export the preset")?.load(id)?
        };
        export_preset_file(&preset, destination)
    }

    /// Validates a preset file the user chose and adds it to the user presets (it is not
    /// applied). A name that is already taken gets a number.
    pub fn import_preset(&mut self, source: &Path) -> Result<PresetEntry, ServiceError> {
        let imported = self
            .presets_store("import the preset")?
            .import_from(source, SystemTime::now())?;
        self.presets_changed();
        Ok(user_entry(imported))
    }

    /// Changes whenever the set or the names of the user presets change.
    pub fn presets_revision(&self) -> u64 {
        self.presets_revision
    }

    /// The window and launch behaviour.
    pub fn behavior(&self) -> BehaviorSettings {
        self.behavior
    }

    /// Applies a partial update of the behaviour and returns the result.
    pub fn update_behavior(&mut self, patch: BehaviorPatch) -> BehaviorSettings {
        let next = self.behavior.patched(patch);
        if next != self.behavior {
            self.behavior = next;
            if let Some(session) = &self.session {
                session
                    .engine
                    .set_silence_source_when_muted(next.silence_soundboard_when_muted);
            }
            self.touch();
        }
        next
    }

    /// The frontend's preferences, an opaque JSON object (`{}` until the frontend stores some).
    pub fn ui_prefs(&self) -> Value {
        Value::Object(self.ui_prefs.clone())
    }

    /// Replaces the frontend's preferences. Must be a JSON object of at most
    /// [`MAX_UI_PREFS_BYTES`](crate::MAX_UI_PREFS_BYTES) bytes.
    pub fn set_ui_prefs(&mut self, value: Value) -> Result<(), ServiceError> {
        let prefs = ui_prefs::validate(value)?;
        if prefs != self.ui_prefs {
            self.ui_prefs = prefs;
            self.touch();
        }
        Ok(())
    }

    /// Switches the visualiser on or off. While off (the default) the taps in the chain copy
    /// nothing and [`take_visual_frame`](Self::take_visual_frame) returns `None`, so a hidden
    /// window costs nothing. Switching restarts the buckets and the spectrum smoothing.
    pub fn set_visualizer_enabled(&mut self, enabled: bool) {
        self.visualizer_enabled = enabled;
        if let Some(session) = &mut self.session {
            session.handles.set_visualizer_enabled(enabled);
        }
    }

    pub fn visualizer_enabled(&self) -> bool {
        self.visualizer_enabled
    }

    /// The next visualiser frame: the spectra and the new waveform buckets of the input and
    /// output taps since the previous call. `None` unless the visualiser is on and the engine
    /// runs.
    pub fn take_visual_frame(&mut self) -> Option<VisualFrame> {
        if !self.visualizer_enabled {
            return None;
        }
        self.session
            .as_mut()
            .map(|session| session.handles.visual_frame())
    }

    /// Starts a "learn silence" run: the gate passes audio and measures the noise floor. The
    /// user must stay quiet until [`finish_gate_learning`](Self::finish_gate_learning).
    pub fn start_gate_learning(&mut self) -> Result<(), ServiceError> {
        let session = self.session.as_ref().ok_or(ServiceError::NotRunning)?;
        if self.settings.chain.get(&format!("{}.enabled", GATE.id)) != Some(&ParamValue::Bool(true))
        {
            return Err(ServiceError::GateDisabled);
        }
        session.handles.set_gate_learning(true);
        self.gate_learn_finished_at = None;
        Ok(())
    }

    /// Ends the run: the gate sets its threshold above the measured noise floor. The new value
    /// shows up in [`param_values`](Self::param_values) and the meters shortly after.
    pub fn finish_gate_learning(&mut self) -> Result<(), ServiceError> {
        let session = self.session.as_ref().ok_or(ServiceError::NotRunning)?;
        session.handles.set_gate_learning(false);
        self.gate_learn_finished_at = Some(Instant::now());
        Ok(())
    }

    /// The equaliser's magnitude response in dB at each of `frequencies` (hertz), for the current
    /// band settings. Computed on the control side, so it works with the engine stopped. It shows
    /// the bands as configured, whether or not the equaliser module is switched on.
    pub fn eq_response(&self, frequencies: &[f32]) -> Vec<f32> {
        let frequencies = &frequencies[..frequencies.len().min(MAX_EQ_RESPONSE_POINTS)];
        let bands = eq_band_settings(&self.settings.chain);
        let mut response = vec![0.0; frequencies.len()];
        ParametricEq::response_db(
            &bands,
            frequencies,
            ENGINE_SAMPLE_RATE as f32,
            &mut response,
        );
        for value in &mut response {
            if !value.is_finite() {
                *value = 0.0;
            }
        }
        response
    }

    /// True once after parameter values changed by something other than a `set_param` call whose
    /// caller already knows the result (a preset, the end of gate learning).
    pub fn take_params_changed(&mut self) -> bool {
        self.settle_gate_learning();
        std::mem::take(&mut self.params_changed)
    }

    /// Current state for the UI. Engine levels cover the time since the previous snapshot. The
    /// settings omit the chain values; fetch those with [`param_values`](Self::param_values).
    pub fn snapshot(&mut self) -> AudioSnapshot {
        self.build_snapshot(true)
    }

    /// Snapshot for secondary observers, without consuming engine meter windows.
    pub fn observe_snapshot(&mut self) -> AudioSnapshot {
        self.build_snapshot(false)
    }

    fn build_snapshot(&mut self, consume: bool) -> AudioSnapshot {
        self.settle_gate_learning();
        if let Some(session) = &mut self.session {
            session.handles.controller.collect_garbage();
            session.handles.pump_impulse_response();
        }
        AudioSnapshot {
            running: self.session.is_some(),
            engine: self.session.as_ref().map(|session| {
                if consume {
                    session.engine.status()
                } else {
                    session.engine.observe_status()
                }
            }),
            settings: self.settings.without_chain(),
            meters: self
                .session
                .as_ref()
                .map(|session| session.handles.read_meters()),
            muted: self.muted,
            stream_mode_active: self.stream_mode.as_ref().is_some_and(StreamMode::is_active),
            chain_order: self.chain_order.ids(),
            visualizer: self.visualizer_enabled,
            recovery: self.recovery.status(Instant::now()),
        }
    }

    /// What the tray menu shows.
    pub fn tray_summary(&self) -> TraySummary {
        let stored_locale = self
            .ui_prefs
            .get(LOCALE_KEY)
            .and_then(Value::as_str)
            .unwrap_or_default();
        TraySummary {
            running: self.session.is_some(),
            muted: self.muted,
            stream_mode: self.stream_mode.as_ref().is_some_and(StreamMode::is_active),
            preset: self.settings.preset.clone(),
            locale: locale::normalize(stored_locale),
            presets_revision: self.presets_revision,
        }
    }

    /// Takes every pending engine event without blocking.
    pub fn drain_events(&mut self) -> Vec<AudioEvent> {
        let events: Vec<AudioEvent> = match &self.session {
            Some(session) => session.engine.events().try_iter().collect(),
            None => Vec::new(),
        };
        events.iter().for_each(log_engine_event);
        events
    }

    /// The settings write that is due now (changes have been quiet for a second, or unsaved for
    /// ten), already serialised. Run [`PendingSave::write`] outside the service lock, and call
    /// [`mark_dirty`](Self::mark_dirty) if it fails so the save is retried.
    pub fn take_pending_save(&mut self) -> Option<PendingSave> {
        self.take_pending_save_at(Instant::now())
    }

    fn take_pending_save_at(&mut self, now: Instant) -> Option<PendingSave> {
        if !self.autosave.is_due(now) {
            return None;
        }
        self.autosave.clear();
        self.prepare_save()
    }

    /// Flags the settings as changed (used to retry after a failed write).
    pub fn mark_dirty(&mut self) {
        self.touch();
    }

    /// Writes any unsaved changes now, synchronously (used when the application exits).
    pub fn flush(&mut self) -> Result<(), ServiceError> {
        let settings = self.flush_settings();
        let library = self.flush_soundboard();
        settings.and(library)
    }

    fn flush_settings(&mut self) -> Result<(), ServiceError> {
        if !self.autosave.is_dirty() {
            return Ok(());
        }
        self.autosave.clear();
        let Some(save) = self.prepare_save() else {
            return Ok(());
        };
        let result = save.write();
        if result.is_err() {
            self.touch();
        }
        result
    }

    /// Notes a change to the persisted state; ignored without a data directory.
    fn touch(&mut self) {
        if self.storage.is_some() {
            self.autosave.mark(Instant::now());
        }
    }

    fn prepare_save(&self) -> Option<PendingSave> {
        let storage = self.storage.as_ref()?;
        Some(storage.settings.prepare_write(&SettingsFile {
            audio: self.settings.clone(),
            chain_order: self.chain_order.clone(),
            behavior: self.behavior,
            shortcuts: self.shortcuts.clone(),
            ui: self.ui_prefs.clone(),
            last_session: self.last_session,
        }))
    }

    fn presets_store(&self, action: &'static str) -> Result<&UserPresetStore, ServiceError> {
        self.storage
            .as_ref()
            .map(|storage| &storage.presets)
            .ok_or_else(|| ServiceError::storage_unavailable(action))
    }

    fn factory_presets_store(
        &self,
        action: &'static str,
    ) -> Result<&FactoryPresetStore, ServiceError> {
        self.storage
            .as_ref()
            .map(|storage| &storage.factory_presets)
            .ok_or_else(|| ServiceError::storage_unavailable(action))
    }

    /// Refuses ids that name no preset (built-in or user).
    fn ensure_known_preset(&self, id: &str) -> Result<(), ServiceError> {
        if presets::is_preset(id) || is_user_preset_id(id) {
            Ok(())
        } else {
            Err(ServiceError::UnknownPreset(id.to_owned()))
        }
    }

    fn characters_store(&self, action: &'static str) -> Result<&UserCharacterStore, ServiceError> {
        self.storage
            .as_ref()
            .map(|storage| &storage.characters)
            .ok_or_else(|| ServiceError::storage_unavailable(action))
    }

    fn factory_store(&self, action: &'static str) -> Result<&FactoryCharacterStore, ServiceError> {
        self.storage
            .as_ref()
            .map(|storage| &storage.factory_characters)
            .ok_or_else(|| ServiceError::storage_unavailable(action))
    }

    /// Accepts every character but the clean voice, and refuses ids that name nothing.
    fn ensure_editable_character(&self, id: &str) -> Result<(), ServiceError> {
        if id == NONE_ID {
            return Err(ServiceError::CharacterReadOnly);
        }
        if !characters::is_character(id) && !is_user_character_id(id) {
            return Err(ServiceError::UnknownCharacter(id.to_owned()));
        }
        Ok(())
    }

    fn characters_changed(&mut self) {
        self.params_changed = true;
        self.touch();
    }

    /// The parameter values character `id` (built-in or user) produces on the current chain.
    fn resolve_character(&self, id: &str) -> Result<ParamMap, ServiceError> {
        if characters::is_character(id) {
            if id != NONE_ID && self.is_hidden_factory(id) {
                return Err(ServiceError::UnknownCharacter(id.to_owned()));
            }
            let overridden = self
                .storage
                .as_ref()
                .and_then(|storage| storage.factory_characters.load(id));
            return match overridden {
                Some(file) => Ok(characters::resolve_user(&file.values, &self.settings.chain)),
                None => characters::resolve(id, &self.settings.chain),
            };
        }
        let Some(storage) = self.storage.as_ref().filter(|_| is_user_character_id(id)) else {
            return Err(ServiceError::UnknownCharacter(id.to_owned()));
        };
        let file = storage.characters.load(id)?;
        Ok(characters::resolve_user(&file.values, &self.settings.chain))
    }

    fn is_hidden_factory(&self, id: &str) -> bool {
        self.storage
            .as_ref()
            .is_some_and(|storage| storage.factory_characters.hidden().contains(id))
    }

    /// The `fx_*` values character `id` has saved, as a full parameter map.
    fn saved_character_values(&self, id: &str) -> Result<ParamMap, ServiceError> {
        let mut resolved = self.resolve_character(id)?;
        resolved.retain(|param_id, _| is_fx_param(param_id));
        Ok(resolved)
    }

    /// True when the `fx_*` values differ from what the active character has saved.
    fn character_is_modified(&mut self) -> bool {
        if self.character_baseline.is_none() {
            let id = self.settings.character.as_deref().unwrap_or(NONE_ID);
            self.character_baseline = self.saved_character_values(id).ok();
        }
        let Some(baseline) = &self.character_baseline else {
            return false;
        };
        baseline
            .iter()
            .any(|(id, saved)| self.settings.chain.get(id) != Some(saved))
    }

    /// At startup the active character's saved values replace the stored `fx_*` ones, so edits
    /// that were never saved do not come back. A character that is gone, deleted or unknown
    /// falls back to `"none"`.
    fn load_active_character(&mut self) {
        let wanted = self
            .settings
            .character
            .clone()
            .unwrap_or_else(|| NONE_ID.to_owned());
        let (id, resolved) = match self.resolve_character(&wanted) {
            Ok(resolved) => (wanted, Some(resolved)),
            Err(_) => (NONE_ID.to_owned(), self.resolve_character(NONE_ID).ok()),
        };
        if let Some(resolved) = resolved {
            self.settings.chain = resolved;
        }
        self.settings.character = Some(id);
        self.character_baseline = None;
    }

    fn presets_changed(&mut self) {
        self.presets_revision += 1;
        self.params_changed = true;
        self.touch();
    }

    /// The parameter values and the module order preset `id` produces on the current chain.
    fn resolve_preset(
        &self,
        id: &str,
    ) -> Result<(BTreeMap<String, ParamValue>, ChainOrder), ServiceError> {
        if presets::is_preset(id) {
            let storage = self.storage.as_ref();
            if storage.is_some_and(|storage| storage.factory_presets.hidden().contains(id)) {
                return Err(ServiceError::UnknownPreset(id.to_owned()));
            }
            return match storage.and_then(|storage| storage.factory_presets.load(id)) {
                Some(file) => Ok((
                    presets::resolve_user(&file.values, &self.settings.chain),
                    file.chain_order,
                )),
                None => Ok((
                    presets::resolve(id, &self.settings.chain)?,
                    ChainOrder::default(),
                )),
            };
        }
        let Some(storage) = self.storage.as_ref().filter(|_| is_user_preset_id(id)) else {
            return Err(ServiceError::UnknownPreset(id.to_owned()));
        };
        let file = storage.presets.load(id)?;
        let values = presets::resolve_user(&file.values, &self.settings.chain);
        Ok((values, file.chain_order))
    }

    /// Moves the live chain (if any) to `order`, then remembers it.
    fn apply_order(&mut self, order: ChainOrder) -> Result<(), ServiceError> {
        if order == self.chain_order {
            return Ok(());
        }
        if let Some(session) = &mut self.session {
            session.handles.apply_order(&order)?;
        }
        self.chain_order = order;
        self.touch();
        Ok(())
    }

    /// True when the voice chain or the module order differ from what the active preset has saved.
    fn preset_is_modified(&mut self) -> bool {
        let Some(id) = self.settings.preset.clone() else {
            return false;
        };
        if self.preset_baseline.is_none() {
            self.preset_baseline = self.resolve_preset(&id).ok();
        }
        let Some((expected, order)) = &self.preset_baseline else {
            return false;
        };
        self.chain_order != *order || !presets::preset_matches(expected, &self.settings.chain)
    }

    /// At startup the active preset's saved values and order replace the stored ones, so edits
    /// that were never saved do not come back. A preset that is gone or deleted is no longer
    /// active; the stored values stay as they are.
    fn load_active_preset(&mut self) {
        let Some(id) = self.settings.preset.clone() else {
            return;
        };
        match self.resolve_preset(&id) {
            Ok((values, order)) => {
                self.settings.chain = values;
                self.chain_order = order;
            }
            Err(_) => self.settings.preset = None,
        }
        self.preset_baseline = None;
    }

    /// Stores `value` (already validated) and applies it to the running chain. Returns whether
    /// it differs from the stored value. The store happens only after a successful apply.
    fn store_and_apply(
        &mut self,
        position: usize,
        value: ParamValue,
    ) -> Result<bool, ServiceError> {
        let id = &registry().descriptors()[position].id;
        let changed = self.settings.chain.get(id) != Some(&value);
        if let Some(session) = &mut self.session {
            session.handles.apply(position, &value)?;
        }
        self.settings.chain.insert(id.clone(), value);
        if changed {
            if id == IR_PARAM_ID {
                self.sync_impulse_response();
            }
            self.touch();
        }
        Ok(changed)
    }

    fn sync_input_gain_mirror(&mut self) {
        if let Some(gain_db) = self
            .settings
            .chain
            .get(INPUT_GAIN_PARAM_ID)
            .and_then(ParamValue::as_float)
        {
            self.settings.input_gain_db = gain_db;
        }
    }

    /// Reads back the threshold the gate set when "learn silence" ended, once the audio thread
    /// has had time to publish it.
    fn settle_gate_learning(&mut self) {
        let Some(finished_at) = self.gate_learn_finished_at else {
            return;
        };
        if finished_at.elapsed() < GATE_LEARN_SETTLE {
            return;
        }
        self.gate_learn_finished_at = None;
        let Some(session) = &self.session else {
            return;
        };
        let Ok(position) = registry().position(GATE_THRESHOLD_PARAM_ID) else {
            return;
        };
        let Some(live) = session.handles.read(position) else {
            return;
        };
        let previous: Option<ParamValue> = self
            .settings
            .chain
            .insert(GATE_THRESHOLD_PARAM_ID.to_owned(), live.clone());
        if previous.as_ref() != Some(&live) {
            self.touch();
        }
        self.params_changed = true;
    }

    fn push_live_settings(&self) {
        let Some(session) = &self.session else {
            return;
        };
        session
            .engine
            .set_monitor_enabled(self.effective_monitoring().voice);
        session
            .engine
            .set_monitor_gain_db(self.settings.monitor_gain_db);
    }
}

fn cycle_id(ids: &[String], current: Option<&str>, step: isize) -> Option<String> {
    if ids.is_empty() {
        return None;
    }
    let position = current.and_then(|active| ids.iter().position(|candidate| candidate == active));
    let target = match position {
        Some(index) => (index as isize + step).rem_euclid(ids.len() as isize) as usize,
        None if step > 0 => 0,
        None => ids.len() - 1,
    };
    Some(ids[target].clone())
}

fn user_entry(info: UserPresetInfo) -> PresetEntry {
    PresetEntry {
        id: info.id,
        kind: PresetKind::User,
        name: Some(info.name),
        overridden: false,
    }
}

fn factory_entry(id: &str, name: &str) -> PresetEntry {
    PresetEntry {
        id: id.to_owned(),
        kind: PresetKind::Factory,
        name: Some(name.to_owned()).filter(|name| name != id),
        overridden: true,
    }
}

fn user_character_entry(info: UserCharacterInfo) -> CharacterEntry {
    CharacterEntry {
        id: info.id,
        kind: PresetKind::User,
        name: Some(info.name),
        overridden: false,
    }
}

/// The Windows build and the architecture, for the diagnostic report.
fn os_description() -> String {
    let arch = std::env::consts::ARCH;
    #[cfg(windows)]
    {
        match fs_routing::current_windows_build() {
            Ok(build) => format!("Windows build {build} ({arch})"),
            Err(error) => format!("Windows, build unknown: {error} ({arch})"),
        }
    }
    #[cfg(not(windows))]
    {
        format!("{} ({arch})", std::env::consts::OS)
    }
}

/// Records an engine event in the log; problems as warnings, recoveries as information.
fn log_engine_event(event: &EngineEvent) {
    match event {
        EngineEvent::StreamError { .. }
        | EngineEvent::DeviceLost { .. }
        | EngineEvent::CableFellBackToShared { .. }
        | EngineEvent::Reconnecting { .. }
        | EngineEvent::MonitorUnavailable { .. } => tracing::warn!(?event, "engine event"),
        EngineEvent::DevicesChanged | EngineEvent::HardwareMuteChanged { .. } => {
            tracing::debug!(?event, "engine event");
        }
        EngineEvent::Reconnected
        | EngineEvent::MonitorRestored
        | EngineEvent::CableRestoredToExclusive => tracing::info!(?event, "engine event"),
    }
}

impl Drop for AudioService {
    fn drop(&mut self) {
        self.stop_session();
    }
}

impl AudioService {
    /// The soundboard player controller: load decoded sounds and play, stop, toggle, stop all and
    /// change volume, trim and mode. It works with the engine stopped (commands are recorded and
    /// the sounds are loaded again whenever the engine starts). Not real-time: control code only.
    pub fn soundboard_controller(&mut self) -> &mut fs_soundboard::Controller {
        &mut self.soundboard_audio.controller
    }

    /// A handle to read which sounds are playing and where, usable from any thread.
    pub fn soundboard_playback(&self) -> fs_soundboard::PlaybackReader {
        self.soundboard_audio.controller.playback()
    }

    /// The soundboard mix settings in force: gains on the cable and the monitor, source
    /// monitoring and ducking (off by default).
    pub fn soundboard_mix(&self) -> PostChainConfig {
        self.soundboard_audio.mix
    }

    /// Sets the soundboard mix, clamped to its ranges, live. Turning soundboard monitoring on
    /// opens the monitor stream even while voice monitoring is off.
    pub fn set_soundboard_mix(&mut self, mix: PostChainConfig) -> PostChainConfig {
        self.soundboard_audio.mix = mix.sanitised();
        self.sync_stream_intent();
        self.soundboard.mark_dirty();
        if let Some(session) = &self.session {
            session
                .engine
                .set_post_chain_config(self.effective_soundboard_mix());
        }
        self.soundboard_audio.mix
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chain::build_default_chain;
    use crate::settings::{MAX_INPUT_GAIN_DB, MIN_INPUT_GAIN_DB};

    fn assert_send<T: Send>() {}

    fn float(service: &mut AudioService, id: &str) -> f32 {
        service.param_values().values[id].as_float().unwrap()
    }

    fn descriptor(id: &str) -> ParamDescriptor {
        let position = registry().position(id).unwrap();
        registry().descriptors()[position].clone()
    }

    #[test]
    fn snapshot_reports_stream_mode_inactive_by_default() {
        let mut service = AudioService::new();
        let snapshot = serde_json::to_value(service.snapshot()).unwrap();
        assert_eq!(snapshot["stream_mode_active"], false);
    }

    #[test]
    fn stream_mode_keeps_intended_soundboard_mix_through_edits_save_and_engine_restart() {
        let dir = TempDir::new();
        let mut service = open(&dir);
        let mut settings = service.settings();
        settings.capture_device_id = Some("test-missing-capture".into());
        settings.cable_device_id = Some("test-missing-cable".into());
        settings.monitor_device_id = Some("test-missing-monitor".into());
        settings.monitor_enabled = true;
        service.apply_settings(settings).unwrap();
        let mix = PostChainConfig {
            monitor_enabled: true,
            ..PostChainConfig::default()
        };
        service.set_soundboard_mix(mix);
        service.start().unwrap();
        assert!(
            service
                .session
                .as_ref()
                .unwrap()
                .engine
                .post_chain_config()
                .monitor_enabled
        );
        service.toggle_stream_mode();
        assert!(
            !service
                .session
                .as_ref()
                .unwrap()
                .engine
                .post_chain_config()
                .monitor_enabled
        );
        service.set_soundboard_mix(PostChainConfig {
            monitor_enabled: false,
            ..mix
        });
        service.set_soundboard_mix(mix);
        assert!(service.soundboard_mix().monitor_enabled);
        assert!(
            !service
                .session
                .as_ref()
                .unwrap()
                .engine
                .post_chain_config()
                .monitor_enabled
        );
        let mut settings = service.settings();
        settings.capture_device_id = Some("another-missing-capture".into());
        service.apply_settings(settings).unwrap();
        assert!(!service.snapshot().engine.unwrap().monitor_enabled);
        assert!(
            !service
                .session
                .as_ref()
                .unwrap()
                .engine
                .post_chain_config()
                .monitor_enabled
        );
        service.flush().unwrap();
        let mut restored = open(&dir);
        assert!(!restored.snapshot().stream_mode_active);
        assert!(restored.soundboard_mix().monitor_enabled);
        service.toggle_stream_mode();
        assert!(service.snapshot().engine.unwrap().monitor_enabled);
        assert!(
            service
                .session
                .as_ref()
                .unwrap()
                .engine
                .post_chain_config()
                .monitor_enabled
        );
    }

    #[test]
    fn service_is_send() {
        assert_send::<AudioService>();
    }

    #[test]
    fn stop_is_idempotent_when_not_running() {
        let mut service = AudioService::new();
        service.stop();
        service.stop();
        assert!(!service.is_running());
    }

    #[test]
    fn idle_snapshot_reports_stopped_with_settings() {
        let mut service = AudioService::new();
        let snapshot = service.snapshot();
        assert!(!snapshot.running);
        assert!(snapshot.engine.is_none());
        assert!(snapshot.meters.is_none());
        assert_eq!(snapshot.settings, AudioSettings::default().without_chain());
        assert!(service.drain_events().is_empty());
    }

    #[test]
    fn setters_clamp_and_store_while_stopped() {
        let mut service = AudioService::new();
        service.set_input_gain_db(500.0).unwrap();
        service.set_monitor_gain_db(-500.0);
        service.set_monitor_enabled(true);
        let settings = service.settings();
        assert_eq!(settings.input_gain_db, MAX_INPUT_GAIN_DB);
        assert_eq!(
            settings.monitor_gain_db,
            fs_audio_engine::MIN_MONITOR_GAIN_DB
        );
        assert!(settings.monitor_enabled);
        service.set_input_gain_db(f32::NAN).unwrap();
        assert_eq!(service.settings().input_gain_db, 0.0);
    }

    #[test]
    fn applying_settings_while_stopped_stores_them_sanitized() {
        let mut service = AudioService::new();
        let applied = service
            .apply_settings(AudioSettings {
                capture_device_id: Some("mic".to_owned()),
                input_gain_db: 99.0,
                ..AudioSettings::default()
            })
            .unwrap();
        assert_eq!(applied.capture_device_id.as_deref(), Some("mic"));
        assert_eq!(applied.input_gain_db, MAX_INPUT_GAIN_DB);
        assert_eq!(
            applied.chain[INPUT_GAIN_PARAM_ID],
            ParamValue::Float(MAX_INPUT_GAIN_DB)
        );
        assert!(!service.is_running());
    }

    #[test]
    fn applying_settings_never_overwrites_the_chain() {
        let mut service = AudioService::new();
        service
            .set_param("compressor.ratio", ParamValue::Float(7.0))
            .unwrap();
        let stale = AudioSettings {
            monitor_enabled: true,
            ..AudioSettings::default()
        };
        service.apply_settings(stale).unwrap();
        assert_eq!(float(&mut service, "compressor.ratio"), 7.0);
        assert!(service.param_values().preset_modified);
        assert!(service.settings().monitor_enabled);
    }

    #[test]
    fn describe_params_is_static_and_serialisable() {
        let service = AudioService::new();
        let descriptors = service.describe_params();
        assert_eq!(descriptors.len(), registry().descriptors().len());
        let json = serde_json::to_value(&descriptors).unwrap();
        let threshold = json
            .as_array()
            .unwrap()
            .iter()
            .find(|entry| entry["id"] == "compressor.threshold_db")
            .unwrap();
        assert_eq!(threshold["kind"], "float");
        assert_eq!(threshold["unit"], "db");
        assert_eq!(threshold["module"], "compressor");
        assert!(threshold["min"].as_f64().unwrap() < threshold["max"].as_f64().unwrap());
        let band_kind = json
            .as_array()
            .unwrap()
            .iter()
            .find(|entry| entry["id"] == "eq.band3.kind")
            .unwrap();
        assert_eq!(band_kind["kind"], "choice");
        assert_eq!(band_kind["group"], "band3");
        assert!(band_kind["options"].as_array().unwrap().len() > 1);
    }

    #[test]
    fn every_parameter_has_a_value() {
        let mut service = AudioService::new();
        let values = service.param_values();
        assert_eq!(values.values.len(), service.describe_params().len());
        assert_eq!(values.preset.as_deref(), Some("natural"));
    }

    #[test]
    fn float_bool_and_choice_values_round_trip() {
        let mut service = AudioService::new();
        let cases = [
            ("compressor.threshold_db", ParamValue::Float(-31.5)),
            ("gate.enabled", ParamValue::Bool(true)),
            (
                "saturation.character",
                ParamValue::Choice("asymmetric".into()),
            ),
            ("eq.band5.kind", ParamValue::Choice("notch".into())),
        ];
        for (id, value) in cases {
            assert_eq!(service.set_param(id, value.clone()).unwrap(), value);
            assert_eq!(service.param_values().values[id], value, "{id}");
        }
    }

    #[test]
    fn floats_are_clamped_to_the_descriptor_range() {
        let mut service = AudioService::new();
        let ratio = descriptor("compressor.ratio");
        let stored = service
            .set_param("compressor.ratio", ParamValue::Float(1.0e6))
            .unwrap();
        assert_eq!(stored, ParamValue::Float(ratio.max));
        service
            .set_param("compressor.ratio", ParamValue::Float(-1.0e6))
            .unwrap();
        assert_eq!(float(&mut service, "compressor.ratio"), ratio.min);
        service.set_input_gain_db(-1.0e6).unwrap();
        assert_eq!(float(&mut service, INPUT_GAIN_PARAM_ID), MIN_INPUT_GAIN_DB);
    }

    #[test]
    fn invalid_requests_are_rejected_with_stable_codes_and_change_nothing() {
        let mut service = AudioService::new();
        let before = service.param_values();
        let cases = [
            (
                "no.such_param",
                ParamValue::Float(1.0),
                "audio.unknown_param",
            ),
            (
                "compressor.ratio",
                ParamValue::Bool(true),
                "audio.invalid_param_value",
            ),
            (
                "compressor.ratio",
                ParamValue::Float(f32::NAN),
                "audio.invalid_param_value",
            ),
            (
                "saturation.character",
                ParamValue::Choice("fuzz".into()),
                "audio.invalid_param_value",
            ),
            (
                "gate.enabled",
                ParamValue::Float(1.0),
                "audio.invalid_param_value",
            ),
        ];
        for (id, value, code) in cases {
            assert_eq!(
                service.set_param(id, value).unwrap_err().code(),
                code,
                "{id}"
            );
        }
        assert_eq!(service.param_values(), before);
    }

    #[test]
    fn a_batch_with_one_invalid_entry_changes_nothing() {
        let mut service = AudioService::new();
        let before = service.param_values();
        let batch = BTreeMap::from([
            ("compressor.ratio".to_owned(), ParamValue::Float(5.0)),
            ("bogus.id".to_owned(), ParamValue::Float(1.0)),
        ]);
        let error = service.set_params(&batch).unwrap_err();
        assert_eq!(error.code(), "audio.unknown_param");
        assert_eq!(service.param_values(), before);
        let valid = BTreeMap::from([
            ("compressor.ratio".to_owned(), ParamValue::Float(5.0)),
            ("gate.enabled".to_owned(), ParamValue::Bool(true)),
        ]);
        let applied = service.set_params(&valid).unwrap();
        assert_eq!(applied.values["compressor.ratio"], ParamValue::Float(5.0));
        assert_eq!(applied.values["gate.enabled"], ParamValue::Bool(true));
    }

    #[test]
    fn parameters_set_while_stopped_are_applied_to_a_new_chain() {
        let mut service = AudioService::new();
        service
            .set_param("gate.threshold_db", ParamValue::Float(-55.0))
            .unwrap();
        service
            .set_param("saturation.enabled", ParamValue::Bool(true))
            .unwrap();
        let (_chain, handles) =
            build_default_chain(&service.settings(), &ChainOrder::default()).unwrap();
        let position = registry().position("gate.threshold_db").unwrap();
        assert_eq!(handles.read(position), Some(ParamValue::Float(-55.0)));
        let (_chain, default_handles) =
            build_default_chain(&AudioSettings::default(), &ChainOrder::default()).unwrap();
        assert!(
            handles.controller.latency_frames() > default_handles.controller.latency_frames(),
            "the saturator is switched on"
        );
    }

    #[test]
    fn the_input_gain_setter_goes_through_the_registry() {
        let mut service = AudioService::new();
        service.set_input_gain_db(5.0).unwrap();
        assert_eq!(float(&mut service, INPUT_GAIN_PARAM_ID), 5.0);
        service
            .set_param(INPUT_GAIN_PARAM_ID, ParamValue::Float(-3.0))
            .unwrap();
        assert_eq!(service.settings().input_gain_db, -3.0);
    }

    #[test]
    fn each_preset_applies_and_leaves_every_value_in_range() {
        let mut service = AudioService::new();
        service.set_input_gain_db(4.0).unwrap();
        for id in service.list_presets() {
            let values = service.apply_preset(id).unwrap();
            assert_eq!(values.preset.as_deref(), Some(id));
            assert_eq!(values.values.len(), registry().descriptors().len());
            for descriptor in registry().descriptors() {
                let value = &values.values[&descriptor.id];
                assert_eq!(
                    &descriptor.coerce(value).unwrap(),
                    value,
                    "{id}: {}",
                    descriptor.id
                );
            }
            assert_eq!(values.values[INPUT_GAIN_PARAM_ID], ParamValue::Float(4.0));
        }
    }

    #[test]
    fn presets_differ_when_applied() {
        let mut service = AudioService::new();
        let mut seen = Vec::new();
        for id in service.list_presets() {
            let values = service.apply_preset(id).unwrap().values;
            assert!(!seen.contains(&values), "{id} repeats an earlier preset");
            seen.push(values);
        }
    }

    #[test]
    fn a_manual_change_marks_the_preset_modified_and_changing_back_clears_it() {
        let mut service = AudioService::new();
        service.apply_preset("radio").unwrap();
        let ratio = service.param_values().values["compressor.ratio"].clone();
        service
            .set_param("compressor.ratio", ratio.clone())
            .unwrap();
        assert_eq!(service.settings().preset.as_deref(), Some("radio"));
        assert!(!service.param_values().preset_modified);
        service
            .set_param("compressor.ratio", ParamValue::Float(2.5))
            .unwrap();
        let edited = service.param_values();
        assert_eq!(edited.preset.as_deref(), Some("radio"));
        assert!(edited.preset_modified);
        service.set_param("compressor.ratio", ratio).unwrap();
        assert!(!service.param_values().preset_modified);
    }

    #[test]
    fn unknown_presets_are_rejected_and_change_nothing() {
        let mut service = AudioService::new();
        let before = service.param_values();
        let error = service.apply_preset("nonexistent").unwrap_err();
        assert_eq!(error.code(), "audio.unknown_preset");
        assert_eq!(service.param_values(), before);
    }

    #[test]
    fn presets_flag_a_parameter_change_for_the_ui_once() {
        let mut service = AudioService::new();
        assert!(!service.take_params_changed());
        service.apply_preset("gaming").unwrap();
        assert!(service.take_params_changed());
        assert!(!service.take_params_changed());
        service
            .set_param("compressor.ratio", ParamValue::Float(2.5))
            .unwrap();
        assert!(!service.take_params_changed(), "the caller already knows");
    }

    #[test]
    fn the_default_service_starts_on_the_natural_preset() {
        let mut service = AudioService::new();
        let values = service.param_values();
        assert_eq!(values.preset.as_deref(), Some("natural"));
        let natural = presets::resolve("natural", &registry().defaults()).unwrap();
        assert_eq!(values.values, natural);
    }

    #[test]
    fn gate_learning_needs_a_running_engine() {
        let mut service = AudioService::new();
        assert_eq!(
            service.start_gate_learning().unwrap_err().code(),
            "audio.not_running"
        );
        assert_eq!(
            service.finish_gate_learning().unwrap_err().code(),
            "audio.not_running"
        );
    }

    #[test]
    fn eq_response_is_flat_for_a_flat_equaliser() {
        let mut service = AudioService::new();
        for band in 1..=fs_dsp::eq::EQ_BAND_COUNT {
            service
                .set_param(&format!("eq.band{band}.enabled"), ParamValue::Bool(false))
                .unwrap();
        }
        let frequencies = [20.0, 100.0, 1_000.0, 10_000.0, 20_000.0];
        assert!(
            service
                .eq_response(&frequencies)
                .iter()
                .all(|db| *db == 0.0)
        );
        service
            .set_param("eq.band2.enabled", ParamValue::Bool(true))
            .unwrap();
        assert!(
            service
                .eq_response(&frequencies)
                .iter()
                .all(|db| *db == 0.0)
        );
    }

    #[test]
    fn eq_response_shows_the_high_pass_and_follows_changes() {
        let mut service = AudioService::new();
        let response = service.eq_response(&[20.0, 80.0, 1_000.0, 10_000.0]);
        assert!(response[0] < -12.0, "20 Hz is cut by the 80 Hz high-pass");
        assert!((response[1] + 3.0).abs() < 0.5, "-3 dB at the corner");
        assert!(response[2].abs() < 0.5);
        assert!(response[3].abs() < 0.5);
        service
            .set_param("eq.band6.gain_db", ParamValue::Float(6.0))
            .unwrap();
        let boosted = service.eq_response(&[3_800.0]);
        assert!(boosted[0] > 5.0);
    }

    #[test]
    fn eq_response_handles_empty_and_oversized_requests() {
        let service = AudioService::new();
        assert!(service.eq_response(&[]).is_empty());
        let many = vec![1_000.0; MAX_EQ_RESPONSE_POINTS + 10];
        assert_eq!(service.eq_response(&many).len(), MAX_EQ_RESPONSE_POINTS);
    }

    // ---- persistence, presets, order, mute, visualiser ----

    use crate::storage::atomic_file::test_support::TempDir;

    const SAVE_DELAY: Duration = Duration::from_secs(2);

    fn data_dir(dir: &TempDir) -> std::path::PathBuf {
        dir.path().join("KodaFX")
    }

    fn open(dir: &TempDir) -> AudioService {
        AudioService::open(&data_dir(dir)).0
    }

    fn save_now(service: &mut AudioService) {
        service
            .take_pending_save_at(Instant::now() + SAVE_DELAY)
            .expect("a save is due")
            .write()
            .unwrap();
    }

    fn reversed() -> Vec<String> {
        ChainOrder::default().ids().into_iter().rev().collect()
    }

    #[test]
    fn frontend_preferences_cannot_overwrite_marked_communications_apps() {
        let mut service = AudioService::new();
        service
            .set_communications_executables(vec!["Teams.exe".into()])
            .unwrap();
        service
            .set_frontend_ui_prefs(
                serde_json::json!({"theme":"dark", "communications_executables": []}),
            )
            .unwrap();
        assert_eq!(service.communications_executables(), vec!["Teams.exe"]);
        assert_eq!(service.ui_prefs()["theme"], "dark");
    }

    #[test]
    fn marked_communications_apps_persist_without_losing_other_preferences() {
        let dir = TempDir::new();
        let mut service = open(&dir);
        service
            .set_ui_prefs(serde_json::json!({"theme":"dark"}))
            .unwrap();
        service
            .set_communications_executables(vec!["Teams.exe".into()])
            .unwrap();
        save_now(&mut service);
        let restored = open(&dir);
        assert_eq!(restored.communications_executables(), vec!["Teams.exe"]);
        assert_eq!(restored.ui_prefs()["theme"], "dark");
    }

    #[test]
    fn a_fresh_data_directory_starts_with_defaults_and_nothing_to_save() {
        let dir = TempDir::new();
        let (mut service, notices) = AudioService::open(&data_dir(&dir));
        assert!(notices.is_empty());
        assert_eq!(service.settings(), AudioSettings::default());
        assert_eq!(service.chain_order(), ChainOrder::default().ids());
        assert_eq!(service.behavior(), BehaviorSettings::default());
        assert_eq!(service.ui_prefs(), serde_json::json!({}));
        assert!(
            service
                .take_pending_save_at(Instant::now() + SAVE_DELAY)
                .is_none()
        );
        assert!(
            !data_dir(&dir).exists(),
            "nothing is created until a change"
        );
    }

    #[test]
    fn changes_are_saved_and_restored_but_the_mute_is_not() {
        let dir = TempDir::new();
        let mut service = open(&dir);
        service
            .set_param("compressor.ratio", ParamValue::Float(7.5))
            .unwrap();
        service.set_input_gain_db(6.0).unwrap();
        service.set_monitor_gain_db(-12.0);
        service.set_chain_order(&reversed()).unwrap();
        // Edits only come back when they were saved into a preset.
        service.save_preset("Mine").unwrap();
        service.set_muted(true);
        service.update_behavior(BehaviorPatch {
            start_minimized: Some(true),
            ..BehaviorPatch::default()
        });
        service
            .set_ui_prefs(serde_json::json!({ "theme": "dark", "locale": "es" }))
            .unwrap();
        assert!(
            service.take_pending_save_at(Instant::now()).is_none(),
            "a change is not saved before the quiet period"
        );
        save_now(&mut service);

        let mut restored = open(&dir);
        assert_eq!(float(&mut restored, "compressor.ratio"), 7.5);
        assert_eq!(restored.settings().input_gain_db, 6.0);
        assert_eq!(restored.settings().monitor_gain_db, -12.0);
        assert_eq!(restored.chain_order(), reversed());
        assert!(restored.behavior().start_minimized);
        assert!(
            !restored.behavior().silence_soundboard_when_muted,
            "the soundboard keeps playing while muted unless the user says otherwise"
        );
        assert_eq!(restored.ui_prefs()["theme"], "dark");
        assert!(
            !restored.is_muted(),
            "the application always starts unmuted"
        );
        assert!(!restored.snapshot().muted);
        assert_eq!(restored.tray_summary().locale, "es");
    }

    #[test]
    fn monitoring_starts_off_even_when_saved_enabled_while_device_and_gain_persist() {
        let dir = TempDir::new();
        std::fs::create_dir_all(data_dir(&dir)).unwrap();
        std::fs::write(
            data_dir(&dir).join("settings.json"),
            serde_json::json!({
                "schema_version": 1,
                "audio": {
                    "monitor_enabled": true,
                    "monitor_device_id": "headphones",
                    "monitor_gain_db": -9.5
                }
            })
            .to_string(),
        )
        .unwrap();

        let (mut service, notices) = AudioService::open(&data_dir(&dir));
        assert!(notices.is_empty());
        assert!(!service.settings().monitor_enabled);
        assert!(!service.snapshot().settings.monitor_enabled);
        assert_eq!(
            service.settings().monitor_device_id.as_deref(),
            Some("headphones")
        );
        assert_eq!(service.settings().monitor_gain_db, -9.5);

        // Toggling monitoring updates session state without queueing a settings save.
        service.set_monitor_enabled(true);
        assert!(service.settings().monitor_enabled);
        assert!(service.snapshot().settings.monitor_enabled);
        assert!(
            service
                .take_pending_save_at(Instant::now() + SAVE_DELAY)
                .is_none()
        );

        // Saving other settings while monitoring is on keeps monitoring off on next open.
        service.set_monitor_gain_db(-4.5);
        save_now(&mut service);
        let mut reopened = open(&dir);
        assert!(!reopened.settings().monitor_enabled);
        assert!(!reopened.snapshot().settings.monitor_enabled);
        assert_eq!(
            reopened.settings().monitor_device_id.as_deref(),
            Some("headphones")
        );
        assert_eq!(reopened.settings().monitor_gain_db, -4.5);
    }

    #[test]
    fn toggling_monitoring_at_runtime_reaches_the_engine() {
        let mut service = AudioService::new();
        service
            .apply_settings(AudioSettings {
                capture_device_id: Some("test-missing-capture".to_owned()),
                cable_device_id: Some("test-missing-cable".to_owned()),
                monitor_device_id: Some("test-missing-monitor".to_owned()),
                ..AudioSettings::default()
            })
            .unwrap();
        service.start().unwrap();
        assert!(!service.snapshot().engine.unwrap().monitor_enabled);

        service.set_monitor_enabled(true);
        assert!(service.settings().monitor_enabled);
        assert!(service.snapshot().engine.unwrap().monitor_enabled);

        service.set_monitor_enabled(false);
        assert!(!service.settings().monitor_enabled);
        assert!(!service.snapshot().engine.unwrap().monitor_enabled);

        service.stop();
    }

    #[test]
    fn a_save_is_due_only_once_per_burst_of_changes() {
        let dir = TempDir::new();
        let mut service = open(&dir);
        service.set_monitor_gain_db(-3.0);
        assert!(
            service
                .take_pending_save_at(Instant::now() + SAVE_DELAY)
                .is_some()
        );
        assert!(
            service
                .take_pending_save_at(Instant::now() + SAVE_DELAY)
                .is_none()
        );
        service.mark_dirty();
        assert!(
            service
                .take_pending_save_at(Instant::now() + SAVE_DELAY)
                .is_some()
        );
    }

    #[test]
    fn a_service_without_a_data_directory_never_saves() {
        let mut service = AudioService::new();
        service.set_monitor_gain_db(-3.0);
        assert!(
            service
                .take_pending_save_at(Instant::now() + SAVE_DELAY)
                .is_none()
        );
        assert!(service.flush().is_ok());
        assert_eq!(
            service.save_preset("x").unwrap_err().code(),
            "audio.settings_io"
        );
        assert_eq!(service.presets().len(), presets::list_presets().len());
    }

    #[test]
    fn the_window_bounds_are_saved_and_restored_but_a_minimised_window_is_ignored() {
        let dir = TempDir::new();
        let mut service = open(&dir);
        assert_eq!(service.last_window_geometry(), None);
        let bounds = WindowGeometry {
            x: 100,
            y: 50,
            width: 1300,
            height: 820,
            maximized: true,
        };
        service.record_window_geometry(bounds);
        service.record_window_geometry(WindowGeometry {
            x: -32000,
            y: -32000,
            ..bounds
        });
        service.flush().unwrap();
        assert_eq!(open(&dir).last_window_geometry(), Some(bounds));
    }

    #[test]
    fn the_engine_state_resumes_from_user_actions_not_from_shutting_down() {
        let dir = TempDir::new();
        let mut service = open(&dir);
        assert!(service.should_start_engine_on_launch(), "first run");
        // Without devices the engine may fail to start; only the user's stop is recorded then.
        service.stop();
        service.flush().unwrap();
        let mut restored = open(&dir);
        assert!(!restored.should_start_engine_on_launch());
        restored.update_behavior(BehaviorPatch {
            resume_engine_state: Some(false),
            ..BehaviorPatch::default()
        });
        assert!(restored.should_start_engine_on_launch());
        restored.record_engine_running(true);
        restored.shut_down();
        restored.flush().unwrap();
        let reopened = open(&dir);
        assert_eq!(reopened.last_session.engine_running, Some(true));
    }

    #[test]
    fn flush_writes_unsaved_changes_once() {
        let dir = TempDir::new();
        let mut service = open(&dir);
        service.update_behavior(BehaviorPatch {
            close_to_tray: Some(false),
            ..BehaviorPatch::default()
        });
        service.flush().unwrap();
        assert!(!open(&dir).behavior().close_to_tray);
        service.flush().unwrap();
    }

    #[test]
    fn a_corrupt_settings_file_is_reported_and_defaults_are_used() {
        let dir = TempDir::new();
        std::fs::create_dir_all(data_dir(&dir)).unwrap();
        std::fs::write(data_dir(&dir).join("settings.json"), b"{ broken").unwrap();
        let (service, notices) = AudioService::open(&data_dir(&dir));
        assert_eq!(notices.len(), 1);
        assert_eq!(notices[0].code, "settings_recovered");
        assert_eq!(service.settings(), AudioSettings::default());
    }

    #[test]
    fn the_ui_preferences_are_validated() {
        let mut service = AudioService::new();
        assert_eq!(
            service
                .set_ui_prefs(serde_json::json!([1]))
                .unwrap_err()
                .code(),
            "audio.invalid_ui_prefs"
        );
        assert_eq!(service.ui_prefs(), serde_json::json!({}));
        service.set_ui_prefs(serde_json::json!({ "a": 1 })).unwrap();
        assert_eq!(service.ui_prefs()["a"], 1);
    }

    #[test]
    fn reordering_validates_persists_and_reports_the_order() {
        let mut service = AudioService::new();
        let before = service.param_values();
        let mut duplicate = ChainOrder::default().ids();
        duplicate[1] = duplicate[0].clone();
        for bad in [duplicate, Vec::new(), vec!["gate".to_owned()]] {
            assert_eq!(
                service.set_chain_order(&bad).unwrap_err().code(),
                "audio.invalid_chain_order"
            );
        }
        assert_eq!(service.param_values(), before);
        let applied = service.set_chain_order(&reversed()).unwrap();
        assert_eq!(applied.chain_order, reversed());
        assert!(applied.preset_modified, "the order is part of a preset");
        assert_eq!(service.snapshot().chain_order, reversed());
        let order = ChainOrder::parse(&reversed()).unwrap();
        let (_chain, handles) = build_default_chain(&service.settings(), &order).unwrap();
        assert_eq!(
            handles.controller.ids(),
            crate::chain_order::slot_ids(&order).as_slice(),
            "the stored order is used for the next chain"
        );
    }

    #[test]
    fn applying_a_factory_preset_restores_the_default_order() {
        let mut service = AudioService::new();
        service.set_chain_order(&reversed()).unwrap();
        let values = service.apply_preset("podcast").unwrap();
        assert_eq!(values.chain_order, ChainOrder::default().ids());
        assert_eq!(values.preset.as_deref(), Some("podcast"));
    }

    #[test]
    fn user_presets_are_saved_listed_applied_renamed_and_deleted() {
        let dir = TempDir::new();
        let mut service = open(&dir);
        service.apply_preset("radio").unwrap();
        service.set_input_gain_db(5.0).unwrap();
        service
            .set_param("compressor.ratio", ParamValue::Float(9.0))
            .unwrap();
        service.set_chain_order(&reversed()).unwrap();
        let revision = service.presets_revision();
        let saved = service.save_preset("My Voice").unwrap();
        assert_eq!(saved.id, "user:my-voice");
        assert_eq!(saved.kind, PresetKind::User);
        assert_eq!(saved.name.as_deref(), Some("My Voice"));
        assert!(service.presets_revision() > revision);
        assert_eq!(
            service.param_values().preset.as_deref(),
            Some("user:my-voice")
        );
        assert_eq!(
            service.save_preset("my voice").unwrap_err().code(),
            "audio.preset_name_conflict"
        );

        let listed = service.presets();
        assert_eq!(listed.len(), presets::list_presets().len() + 1);
        assert_eq!(listed.last(), Some(&saved));
        assert!(
            listed[..listed.len() - 1]
                .iter()
                .all(|entry| entry.kind == PresetKind::Factory)
        );

        // Applying it on a different chain restores values and order, but not the input gain.
        service.apply_preset("natural").unwrap();
        service.set_input_gain_db(-4.0).unwrap();
        let applied = service.apply_preset("user:my-voice").unwrap();
        assert_eq!(applied.values["compressor.ratio"], ParamValue::Float(9.0));
        assert_eq!(applied.values[INPUT_GAIN_PARAM_ID], ParamValue::Float(-4.0));
        assert_eq!(applied.chain_order, reversed());
        assert_eq!(applied.preset.as_deref(), Some("user:my-voice"));
        assert!(service.take_params_changed());

        let renamed = service.rename_preset("user:my-voice", "Studio").unwrap();
        assert_eq!(renamed.id, "user:my-voice");
        assert_eq!(
            service.presets().last().unwrap().name.as_deref(),
            Some("Studio")
        );

        service
            .set_param("compressor.ratio", ParamValue::Float(3.0))
            .unwrap();
        service.overwrite_preset("user:my-voice").unwrap();
        service.apply_preset("natural").unwrap();
        let again = service.apply_preset("user:my-voice").unwrap();
        assert_eq!(again.values["compressor.ratio"], ParamValue::Float(3.0));

        service.delete_preset("user:my-voice").unwrap();
        assert_eq!(service.param_values().preset, None);
        assert_eq!(service.presets().len(), presets::list_presets().len());
        assert_eq!(
            service.apply_preset("user:my-voice").unwrap_err().code(),
            "audio.unknown_preset"
        );
    }

    #[test]
    fn bad_preset_ids_are_unknown() {
        let dir = TempDir::new();
        let mut service = open(&dir);
        for bad in ["user:../../x", "user:ghost", "ghost"] {
            assert_eq!(
                service.apply_preset(bad).unwrap_err().code(),
                "audio.unknown_preset",
                "{bad}"
            );
            assert_eq!(
                service.delete_preset(bad).unwrap_err().code(),
                "audio.unknown_preset",
                "{bad}"
            );
        }
    }

    #[test]
    fn a_built_in_preset_is_saved_over_and_keeps_its_values_after_a_restart() {
        let dir = TempDir::new();
        let mut service = open(&dir);
        service.apply_preset("podcast").unwrap();
        service
            .set_param("compressor.ratio", ParamValue::Float(9.0))
            .unwrap();
        service.set_chain_order(&reversed()).unwrap();
        assert!(service.param_values().preset_modified);
        let entry = service.overwrite_preset("podcast").unwrap();
        assert!(entry.overridden && entry.name.is_none());
        assert!(!service.param_values().preset_modified);
        save_now(&mut service);

        let mut restored = open(&dir);
        assert_eq!(restored.param_values().preset.as_deref(), Some("podcast"));
        assert_eq!(float(&mut restored, "compressor.ratio"), 9.0);
        assert_eq!(restored.chain_order(), reversed());
        assert!(!restored.param_values().preset_modified);
        // Applying another preset and coming back gives the saved values, not the factory ones.
        restored.apply_preset("natural").unwrap();
        let again = restored.apply_preset("podcast").unwrap();
        assert_eq!(again.values["compressor.ratio"], ParamValue::Float(9.0));
        assert_eq!(again.chain_order, reversed());
        assert!(
            restored
                .presets()
                .iter()
                .any(|entry| entry.id == "podcast" && entry.overridden)
        );
    }

    #[test]
    fn unsaved_preset_edits_do_not_come_back_at_start() {
        let dir = TempDir::new();
        let mut service = open(&dir);
        service.apply_preset("radio").unwrap();
        let factory = float(&mut service, "compressor.ratio");
        service
            .set_param("compressor.ratio", ParamValue::Float(factory + 1.0))
            .unwrap();
        save_now(&mut service);
        let mut restored = open(&dir);
        assert_eq!(restored.param_values().preset.as_deref(), Some("radio"));
        assert_eq!(float(&mut restored, "compressor.ratio"), factory);
        assert!(!restored.param_values().preset_modified);
    }

    #[test]
    fn a_built_in_preset_can_be_renamed_hidden_and_restored() {
        let dir = TempDir::new();
        let mut service = open(&dir);
        let renamed = service.rename_preset("gaming", "Mis partidas").unwrap();
        assert_eq!(renamed.name.as_deref(), Some("Mis partidas"));
        assert!(renamed.overridden);
        let values = service.apply_preset("gaming").unwrap().values;
        // The rename kept the factory values.
        let factory = presets::resolve("gaming", &registry().defaults()).unwrap();
        assert_eq!(values["gate.threshold_db"], factory["gate.threshold_db"]);
        assert_eq!(
            service.rename_preset("gaming", " ").unwrap_err().code(),
            "audio.invalid_preset_name"
        );
        service.save_preset("Mine").unwrap();
        assert_eq!(
            service.rename_preset("gaming", "mine").unwrap_err().code(),
            "audio.preset_name_conflict"
        );

        let revision = service.presets_revision();
        service.apply_preset("gaming").unwrap();
        service.delete_preset("gaming").unwrap();
        assert!(service.presets_revision() > revision);
        assert_eq!(service.param_values().preset, None, "the chain stays");
        let ids: Vec<String> = service.presets().into_iter().map(|e| e.id).collect();
        assert!(!ids.contains(&"gaming".to_owned()));
        assert!(ids.contains(&"user:mine".to_owned()));
        assert_eq!(
            service.apply_preset("gaming").unwrap_err().code(),
            "audio.unknown_preset"
        );
        save_now(&mut service);
        let hidden_after_restart = open(&dir);
        assert!(
            !hidden_after_restart
                .presets()
                .iter()
                .any(|e| e.id == "gaming")
        );

        service.apply_preset("radio").unwrap();
        service
            .set_param("compressor.ratio", ParamValue::Float(9.0))
            .unwrap();
        let restored = service.restore_factory_presets().unwrap();
        assert_eq!(restored.preset.as_deref(), Some("radio"));
        assert!(
            !restored.preset_modified,
            "the active built-in is applied again"
        );
        let entries = service.presets();
        let gaming = entries.iter().find(|e| e.id == "gaming").unwrap();
        assert!(!gaming.overridden && gaming.name.is_none());
        assert!(
            entries.iter().any(|e| e.id == "user:mine"),
            "user presets stay"
        );
        assert_eq!(
            entries
                .iter()
                .filter(|e| e.kind == PresetKind::Factory)
                .count(),
            5
        );
    }

    #[test]
    fn deleting_a_built_in_that_was_never_overridden_does_not_touch_the_others() {
        let dir = TempDir::new();
        let mut service = open(&dir);
        service.delete_preset("warm").unwrap();
        let ids: Vec<String> = service.presets().into_iter().map(|e| e.id).collect();
        assert_eq!(ids, ["natural", "podcast", "radio", "gaming"]);
        service.apply_preset("natural").unwrap();
        assert!(service.preset_matches("natural").unwrap());
    }

    #[test]
    fn a_hidden_active_preset_is_forgotten_at_start_and_the_chain_is_kept() {
        let dir = TempDir::new();
        let mut service = open(&dir);
        service.apply_preset("warm").unwrap();
        save_now(&mut service);
        // Another instance deleted it meanwhile.
        FactoryPresetStore::new(&data_dir(&dir))
            .hide("warm")
            .unwrap();
        let mut restored = open(&dir);
        let values = restored.param_values();
        assert_eq!(values.preset, None);
        assert!(!values.preset_modified);
    }

    #[test]
    fn exporting_an_overridden_built_in_writes_its_saved_values_and_name() {
        let dir = TempDir::new();
        let mut service = open(&dir);
        service.apply_preset("warm").unwrap();
        service
            .set_param("compressor.ratio", ParamValue::Float(8.0))
            .unwrap();
        service.overwrite_preset("warm").unwrap();
        service.rename_preset("warm", "Cozy").unwrap();
        let target = dir.path().join("cozy.fspreset");
        service.export_preset("warm", &target).unwrap();
        let file = PresetFile::from_bytes(&std::fs::read(&target).unwrap()).unwrap();
        assert_eq!(file.name, "Cozy");
        assert_eq!(file.values["compressor.ratio"], ParamValue::Float(8.0));
    }

    #[test]
    fn a_user_preset_is_modified_by_edits_and_reverted_by_applying_it_again() {
        let dir = TempDir::new();
        let mut service = open(&dir);
        service.apply_preset("radio").unwrap();
        service.save_preset("Mine").unwrap();
        assert!(!service.param_values().preset_modified);
        service
            .set_param("gate.threshold_db", ParamValue::Float(-30.0))
            .unwrap();
        assert!(service.param_values().preset_modified);
        let reverted = service.apply_preset("user:mine").unwrap();
        assert!(!reverted.preset_modified);
        // Effects edits never count against a voice preset.
        service
            .set_param("fx_pitch.pitch_semitones", ParamValue::Float(3.0))
            .unwrap();
        assert!(!service.param_values().preset_modified);
    }

    #[test]
    fn the_active_user_preset_survives_a_restart_unless_its_file_is_gone() {
        let dir = TempDir::new();
        let mut service = open(&dir);
        service.save_preset("Keeper").unwrap();
        save_now(&mut service);
        assert_eq!(open(&dir).settings().preset.as_deref(), Some("user:keeper"));
        service.delete_preset("user:keeper").unwrap();
        // The stored settings still name the deleted preset: reopening forgets it.
        std::fs::write(
            data_dir(&dir).join("settings.json"),
            serde_json::json!({ "audio": { "preset": "user:keeper" } }).to_string(),
        )
        .unwrap();
        assert_eq!(open(&dir).settings().preset, None);
    }

    #[test]
    fn presets_export_and_import_through_files() {
        let dir = TempDir::new();
        let mut service = open(&dir);
        service
            .set_param("gate.threshold_db", ParamValue::Float(-47.0))
            .unwrap();
        service.set_chain_order(&reversed()).unwrap();
        service.save_preset("Travel").unwrap();
        let file = dir.path().join("out").join("travel.fspreset");
        service.export_preset("user:travel", &file).unwrap();
        let imported = service.import_preset(&file).unwrap();
        assert_eq!(imported.name.as_deref(), Some("Travel (2)"));
        let applied = service.apply_preset(&imported.id).unwrap();
        assert_eq!(
            applied.values["gate.threshold_db"],
            ParamValue::Float(-47.0)
        );
        assert_eq!(applied.chain_order, reversed());
        // Factory presets can be exported too, under their English name.
        let factory = dir.path().join("out").join("radio.fspreset");
        service.export_preset("radio", &factory).unwrap();
        let again = service.import_preset(&factory).unwrap();
        assert_eq!(
            again.name.as_deref(),
            Some(locale::translate("en", "audio.preset.radio").as_str())
        );
        assert_eq!(
            service
                .export_preset("user:ghost", &factory)
                .unwrap_err()
                .code(),
            "audio.unknown_preset"
        );
        let broken = dir.path().join("broken.fspreset");
        std::fs::write(&broken, b"nope").unwrap();
        assert_eq!(
            service.import_preset(&broken).unwrap_err().code(),
            "audio.invalid_preset_file"
        );
    }

    #[test]
    fn the_soundboard_while_muted_choice_is_saved_and_restored() {
        let dir = TempDir::new();
        let mut service = open(&dir);
        service.update_behavior(BehaviorPatch {
            silence_soundboard_when_muted: Some(true),
            ..BehaviorPatch::default()
        });
        save_now(&mut service);
        assert!(open(&dir).behavior().silence_soundboard_when_muted);
    }

    #[test]
    fn mute_and_visualiser_state_are_reported_and_idle_without_an_engine() {
        let mut service = AudioService::new();
        assert!(!service.snapshot().muted);
        service.set_muted(true);
        assert!(service.is_muted());
        assert!(service.snapshot().muted);
        assert!(service.tray_summary().muted);
        assert!(!service.snapshot().visualizer);
        assert!(service.take_visual_frame().is_none());
        service.set_visualizer_enabled(true);
        assert!(service.snapshot().visualizer);
        assert!(service.take_visual_frame().is_none(), "no engine, no frame");
    }

    #[test]
    fn the_tray_summary_follows_the_state() {
        let mut service = AudioService::new();
        let summary = service.tray_summary();
        assert!(!summary.running);
        assert_eq!(summary.locale, "en");
        assert_eq!(summary.preset.as_deref(), Some("natural"));
        service
            .set_ui_prefs(serde_json::json!({ "locale": "es-MX" }))
            .unwrap();
        assert_eq!(service.tray_summary().locale, "es");
        service.apply_preset("warm").unwrap();
        assert_eq!(service.tray_summary().preset.as_deref(), Some("warm"));
    }

    #[test]
    fn character_presets_and_chain_presets_are_independent_domains() {
        let mut service = AudioService::new();
        assert_eq!(service.param_values().preset.as_deref(), Some("natural"));
        assert_eq!(service.param_values().character.as_deref(), Some("none"));
        assert!(service.param_values().fx_enabled);

        // Applying a character sets fx_* without clearing `preset` or changing non-FX params.
        service
            .set_param("gate.threshold_db", ParamValue::Float(-48.0))
            .unwrap();
        let after_char = service.apply_character("chipmunk").unwrap();
        assert_eq!(after_char.character.as_deref(), Some("chipmunk"));
        assert_eq!(after_char.preset.as_deref(), Some("natural"));
        assert_eq!(
            after_char.values["gate.threshold_db"],
            ParamValue::Float(-48.0)
        );
        assert_eq!(
            after_char.values["fx_pitch.enabled"],
            ParamValue::Bool(true)
        );

        // Applying a factory preset preserves `character` and all `fx_*` params.
        let after_preset = service.apply_preset("podcast").unwrap();
        assert_eq!(after_preset.preset.as_deref(), Some("podcast"));
        assert_eq!(after_preset.character.as_deref(), Some("chipmunk"));
        assert_eq!(
            after_preset.values["fx_pitch.enabled"],
            ParamValue::Bool(true)
        );
        assert_eq!(
            after_preset.values["fx_pitch.pitch_semitones"],
            ParamValue::Float(12.0)
        );

        // Changing a non-FX param marks the preset modified and leaves the character alone.
        service
            .set_param("compressor.ratio", ParamValue::Float(6.0))
            .unwrap();
        let after_voice_edit = service.param_values();
        assert_eq!(after_voice_edit.preset.as_deref(), Some("podcast"));
        assert!(after_voice_edit.preset_modified);
        assert!(!after_voice_edit.character_modified);
        assert_eq!(after_voice_edit.character.as_deref(), Some("chipmunk"));

        // Re-applying preset then editing an `fx_*` param keeps the character (now modified), and
        // the preset still matches.
        service.apply_preset("radio").unwrap();
        service
            .set_param("fx_pitch.pitch_semitones", ParamValue::Float(3.5))
            .unwrap();
        let after_fx_edit = service.param_values();
        assert_eq!(after_fx_edit.preset.as_deref(), Some("radio"));
        assert_eq!(after_fx_edit.character.as_deref(), Some("chipmunk"));
        assert!(after_fx_edit.character_modified);
        assert!(service.preset_matches("radio").unwrap());

        // `set_params` touching only FX keeps the preset and the character, which reads modified.
        service.apply_character("demon").unwrap();
        assert!(!service.param_values().character_modified);
        let mut fx_only = BTreeMap::new();
        fx_only.insert("fx_reverb.mix".to_owned(), ParamValue::Float(0.1));
        let values = service.set_params(&fx_only).unwrap();
        assert_eq!(values.preset.as_deref(), Some("radio"));
        assert_eq!(values.character.as_deref(), Some("demon"));
        assert!(values.character_modified);
    }

    #[test]
    fn user_characters_round_trip_and_set_only_fx_params() {
        let dir = TempDir::new();
        let mut service = open(&dir);
        service.apply_character("giant").unwrap();
        service
            .set_param("fx_pitch.pitch_semitones", ParamValue::Float(-3.0))
            .unwrap();
        service
            .set_param("gate.threshold_db", ParamValue::Float(-44.0))
            .unwrap();
        assert_eq!(service.param_values().character.as_deref(), Some("giant"));
        assert!(service.param_values().character_modified);

        let saved = service.save_character("My Giant").unwrap();
        assert!(!service.param_values().character_modified);
        assert_eq!(saved.id, "user:my-giant");
        assert_eq!(saved.kind, PresetKind::User);
        assert_eq!(saved.name.as_deref(), Some("My Giant"));
        assert_eq!(
            service.param_values().character.as_deref(),
            Some("user:my-giant")
        );
        assert_eq!(
            service.characters().len(),
            characters::list_characters().len() + 1
        );
        assert_eq!(service.characters().last(), Some(&saved));
        assert_eq!(
            service.save_character("my giant").unwrap_err().code(),
            "audio.preset_name_conflict"
        );

        // Applying it elsewhere restores the fx values and leaves the chain alone.
        service.apply_character("none").unwrap();
        service
            .set_param("gate.threshold_db", ParamValue::Float(-20.0))
            .unwrap();
        let applied = service.apply_character("user:my-giant").unwrap();
        assert_eq!(
            applied.values["fx_pitch.pitch_semitones"],
            ParamValue::Float(-3.0)
        );
        assert_eq!(applied.values["fx_reverb.enabled"], ParamValue::Bool(true));
        assert_eq!(
            applied.values["gate.threshold_db"],
            ParamValue::Float(-20.0)
        );
        assert_eq!(applied.character.as_deref(), Some("user:my-giant"));

        // Survives a restart.
        save_now(&mut service);
        let mut reopened = open(&dir);
        assert_eq!(
            reopened.param_values().character.as_deref(),
            Some("user:my-giant")
        );
        assert_eq!(reopened.characters().last().unwrap().id, "user:my-giant");
    }

    #[test]
    fn user_characters_are_renamed_deleted_and_only_the_clean_voice_is_read_only() {
        let dir = TempDir::new();
        let mut service = open(&dir);
        let saved = service.save_character("Mine").unwrap();
        let renamed = service.rename_character(&saved.id, "Yours").unwrap();
        assert_eq!(renamed.id, saved.id);
        assert_eq!(
            service.characters().last().unwrap().name.as_deref(),
            Some("Yours")
        );

        assert_eq!(
            service.delete_character("none").unwrap_err().code(),
            "audio.character_read_only"
        );
        assert_eq!(
            service.rename_character("none", "x").unwrap_err().code(),
            "audio.character_read_only"
        );
        for bad in ["user:../../x", "user:ghost", "wizard"] {
            assert_eq!(
                service.apply_character(bad).unwrap_err().code(),
                "audio.unknown_character",
                "{bad}"
            );
            assert_eq!(
                service.delete_character(bad).unwrap_err().code(),
                "audio.unknown_character",
                "{bad}"
            );
        }

        // Deleting the active character hands over to the clean voice.
        assert_eq!(
            service.param_values().character.as_deref(),
            Some("user:mine")
        );
        let after = service.delete_character("user:mine").unwrap();
        assert_eq!(after.character.as_deref(), Some("none"));
        assert_eq!(
            service.characters().len(),
            characters::list_characters().len()
        );
    }

    #[test]
    fn an_active_user_character_whose_file_is_gone_falls_back_to_none_at_load() {
        let dir = TempDir::new();
        let mut service = open(&dir);
        service.save_character("Keeper").unwrap();
        save_now(&mut service);
        assert_eq!(
            open(&dir).settings().character.as_deref(),
            Some("user:keeper")
        );
        service.delete_character("user:keeper").unwrap();
        std::fs::write(
            data_dir(&dir).join("settings.json"),
            serde_json::json!({ "audio": { "character": "user:keeper" } }).to_string(),
        )
        .unwrap();
        assert_eq!(open(&dir).settings().character.as_deref(), Some("none"));
    }

    #[test]
    fn a_corrupt_character_file_neither_crashes_nor_hides_other_characters() {
        let dir = TempDir::new();
        let mut service = open(&dir);
        service.save_character("Good").unwrap();
        let folder = data_dir(&dir).join("characters");
        std::fs::write(folder.join("bad.fscharacter"), b"\0\0 garbage").unwrap();
        let ids: Vec<String> = service.characters().into_iter().map(|c| c.id).collect();
        assert_eq!(ids.len(), characters::list_characters().len() + 1);
        assert!(ids.contains(&"user:good".to_owned()));
        assert!(!ids.contains(&"user:bad".to_owned()));
        assert!(service.apply_character("user:bad").is_err());
        assert!(service.apply_character("robot").is_ok());
    }

    #[test]
    fn a_user_character_missing_params_takes_defaults() {
        let dir = TempDir::new();
        let mut service = open(&dir);
        let folder = data_dir(&dir).join("characters");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(
            folder.join("sparse.fscharacter"),
            serde_json::json!({
                "format": "fscharacter", "version": 1, "name": "Sparse",
                "values": { "fx_pitch.enabled": true, "fx_future.param": 3, "eq.band1.gain_db": 9.0 }
            })
            .to_string(),
        )
        .unwrap();
        service.apply_character("megaphone").unwrap();
        let applied = service.apply_character("user:sparse").unwrap();
        let defaults = registry().defaults();
        assert_eq!(applied.values["fx_pitch.enabled"], ParamValue::Bool(true));
        assert_eq!(applied.values["fx_radio.enabled"], ParamValue::Bool(false));
        assert_eq!(
            applied.values["fx_radio.drive_db"],
            defaults["fx_radio.drive_db"]
        );
        assert_eq!(
            applied.values["eq.band1.gain_db"],
            defaults["eq.band1.gain_db"]
        );
    }

    #[test]
    fn a_character_saved_before_autotune_and_vocoder_existed_still_loads() {
        let dir = TempDir::new();
        let mut service = open(&dir);
        let folder = data_dir(&dir).join("characters");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(
            folder.join("legacy.fscharacter"),
            serde_json::json!({
                "format": "fscharacter", "version": 1, "name": "Legacy",
                "values": {
                    "fx_pitch.enabled": true, "fx_pitch.pitch_semitones": 4.0,
                    "fx_reverb.enabled": true, "fx_reverb.mix": 0.3
                }
            })
            .to_string(),
        )
        .unwrap();
        service.apply_character("tuned").unwrap();
        let applied = service.apply_character("user:legacy").unwrap();
        let defaults = registry().defaults();
        assert_eq!(applied.values["fx_pitch.enabled"], ParamValue::Bool(true));
        assert_eq!(
            applied.values["fx_autotune.enabled"],
            ParamValue::Bool(false)
        );
        assert_eq!(
            applied.values["fx_vocoder.enabled"],
            ParamValue::Bool(false)
        );
        for id in [
            "fx_autotune.key",
            "fx_autotune.scale",
            "fx_autotune.speed_ms",
            "fx_vocoder.bands",
            "fx_vocoder.carrier_hz",
        ] {
            assert_eq!(applied.values[id], defaults[id], "{id}");
        }
    }

    #[test]
    fn character_cycling_visits_factory_then_user_characters() {
        let dir = TempDir::new();
        let mut service = open(&dir);
        service.save_character("Zeta").unwrap();
        service
            .set_param("fx_delay.mix", ParamValue::Float(0.5))
            .unwrap();
        service.save_character("Alpha").unwrap();
        let ids: Vec<String> = service.characters().into_iter().map(|c| c.id).collect();
        let factory = characters::list_characters().len();
        assert_eq!(&ids[factory..], ["user:alpha", "user:zeta"]);

        service.apply_character("tuned").unwrap();
        let next = service.next_character().unwrap();
        assert_eq!(next.character.as_deref(), Some("user:alpha"));
        let next = service.next_character().unwrap();
        assert_eq!(next.character.as_deref(), Some("user:zeta"));
        let wrapped = service.next_character().unwrap();
        assert_eq!(wrapped.character.as_deref(), Some("none"));
        let prev = service.prev_character().unwrap();
        assert_eq!(prev.character.as_deref(), Some("user:zeta"));
        let prev = service.prev_character().unwrap();
        assert_eq!(prev.character.as_deref(), Some("user:alpha"));
        let prev = service.prev_character().unwrap();
        assert_eq!(prev.character.as_deref(), Some("tuned"));
    }

    #[test]
    fn character_cycling_and_master_fx_switch_preserve_sub_switches() {
        let mut service = AudioService::new();
        assert_eq!(service.list_characters()[0], "none");

        let next = service.next_character().unwrap();
        assert_eq!(next.character.as_deref(), Some("high"));

        let prev = service.prev_character().unwrap();
        assert_eq!(prev.character.as_deref(), Some("none"));
        assert_eq!(prev.values["fx_pitch.enabled"], ParamValue::Bool(false));

        let wrapped_prev = service.prev_character().unwrap();
        assert_eq!(wrapped_prev.character.as_deref(), Some("tuned"));
        let wrapped_next = service.next_character().unwrap();
        assert_eq!(wrapped_next.character.as_deref(), Some("none"));

        service.apply_character("robot").unwrap();
        let disabled = service.set_fx_enabled(false).unwrap();
        assert!(!disabled.fx_enabled);
        assert_eq!(disabled.character.as_deref(), Some("robot"));
        assert_eq!(
            disabled.values["fx_ringmod.enabled"],
            ParamValue::Bool(true)
        );

        let reenabled = service.set_fx_enabled(true).unwrap();
        assert!(reenabled.fx_enabled);
        assert_eq!(reenabled.character.as_deref(), Some("robot"));
        assert_eq!(
            reenabled.values["fx_ringmod.enabled"],
            ParamValue::Bool(true)
        );

        // A manual FX edit keeps the character, and cycling moves on from it, dropping the edit.
        service
            .set_param("fx_ringmod.mix", ParamValue::Float(0.2))
            .unwrap();
        assert_eq!(service.param_values().character.as_deref(), Some("robot"));
        let next = service.next_character().unwrap();
        assert_eq!(next.character.as_deref(), Some("child"));
        assert!(!next.character_modified);
    }

    #[test]
    fn editing_marks_the_voice_modified_and_revert_restores_its_saved_values() {
        let mut service = AudioService::new();
        service.apply_character("chipmunk").unwrap();
        assert!(!service.param_values().character_modified);

        service
            .set_param("fx_pitch.pitch_semitones", ParamValue::Float(1.0))
            .unwrap();
        let edited = service.param_values();
        assert_eq!(edited.character.as_deref(), Some("chipmunk"));
        assert!(edited.character_modified);

        // Editing back to the saved value is no longer a modification.
        service
            .set_param("fx_pitch.pitch_semitones", ParamValue::Float(12.0))
            .unwrap();
        assert!(!service.param_values().character_modified);

        service
            .set_param("fx_reverb.enabled", ParamValue::Bool(true))
            .unwrap();
        assert!(service.param_values().character_modified);
        let reverted = service.apply_character("chipmunk").unwrap();
        assert!(!reverted.character_modified);
        assert_eq!(
            reverted.values["fx_reverb.enabled"],
            ParamValue::Bool(false)
        );

        // Edits on the clean voice are modifications of it too.
        service.apply_character("none").unwrap();
        service
            .set_param("fx_delay.enabled", ParamValue::Bool(true))
            .unwrap();
        assert!(service.param_values().character_modified);
    }

    #[test]
    fn saving_overwrites_the_active_user_voice_and_a_built_in_through_an_override() {
        let dir = TempDir::new();
        let mut service = open(&dir);
        service.apply_character("giant").unwrap();
        let saved = service.save_character("Mine").unwrap();
        service
            .set_param("fx_pitch.pitch_semitones", ParamValue::Float(-2.0))
            .unwrap();
        let after = service.save_active_character().unwrap();
        assert!(!after.character_modified);
        assert_eq!(after.character.as_deref(), Some(saved.id.as_str()));
        service.apply_character("none").unwrap();
        let applied = service.apply_character(&saved.id).unwrap();
        assert_eq!(
            applied.values["fx_pitch.pitch_semitones"],
            ParamValue::Float(-2.0)
        );

        // A built-in is overridden in place: same id, new values, flagged as overridden.
        service.apply_character("robot").unwrap();
        service
            .set_param("fx_ringmod.mix", ParamValue::Float(0.3))
            .unwrap();
        let after = service.save_active_character().unwrap();
        assert!(!after.character_modified);
        let robot = service
            .characters()
            .into_iter()
            .find(|entry| entry.id == "robot")
            .unwrap();
        assert!(robot.overridden);
        assert_eq!(robot.name, None);
        service.apply_character("none").unwrap();
        let applied = service.apply_character("robot").unwrap();
        assert_eq!(applied.values["fx_ringmod.mix"], ParamValue::Float(0.3));
        // The override survives a restart.
        save_now(&mut service);
        let mut reopened = open(&dir);
        assert_eq!(
            reopened.param_values().values["fx_ringmod.mix"],
            ParamValue::Float(0.3)
        );

        // The clean voice cannot be saved over.
        service.apply_character("none").unwrap();
        assert_eq!(
            service.save_active_character().unwrap_err().code(),
            "audio.character_read_only"
        );
    }

    #[test]
    fn built_in_voices_can_be_renamed_deleted_and_restored() {
        let dir = TempDir::new();
        let mut service = open(&dir);
        let renamed = service.rename_character("ghost", "Casper").unwrap();
        assert_eq!(renamed.id, "ghost");
        assert_eq!(renamed.name.as_deref(), Some("Casper"));
        assert!(renamed.overridden);
        // The rename keeps the factory values.
        let applied = service.apply_character("ghost").unwrap();
        assert_eq!(applied.values["fx_reverb.enabled"], ParamValue::Bool(true));
        service.save_character("Mine").unwrap();
        assert_eq!(
            service
                .rename_character("ghost", "mine")
                .unwrap_err()
                .code(),
            "audio.preset_name_conflict"
        );

        service.apply_character("ghost").unwrap();
        let after = service.delete_character("ghost").unwrap();
        assert_eq!(after.character.as_deref(), Some("none"));
        let ids: Vec<String> = service.characters().into_iter().map(|c| c.id).collect();
        assert!(!ids.contains(&"ghost".to_owned()));
        assert!(ids.contains(&"user:mine".to_owned()));
        assert_eq!(
            service.apply_character("ghost").unwrap_err().code(),
            "audio.unknown_character"
        );

        service.apply_character("robot").unwrap();
        service
            .set_param("fx_ringmod.mix", ParamValue::Float(0.3))
            .unwrap();
        service.save_active_character().unwrap();
        service
            .set_param("fx_ringmod.mix", ParamValue::Float(0.1))
            .unwrap();
        let restored = service.restore_factory_characters().unwrap();
        // Active built-in goes back to its factory values, edits dropped.
        assert_eq!(restored.character.as_deref(), Some("robot"));
        assert!(!restored.character_modified);
        assert_ne!(restored.values["fx_ringmod.mix"], ParamValue::Float(0.3));
        let entries = service.characters();
        assert_eq!(
            entries
                .iter()
                .filter(|entry| entry.kind == PresetKind::Factory)
                .count(),
            characters::list_characters().len()
        );
        assert!(entries.iter().all(|entry| !entry.overridden));
        assert!(entries.iter().any(|entry| entry.id == "user:mine"));
        assert!(service.apply_character("ghost").is_ok());
    }

    #[test]
    fn cycling_skips_hidden_built_ins() {
        let dir = TempDir::new();
        let mut service = open(&dir);
        service.delete_character("high").unwrap();
        service.delete_character("chipmunk").unwrap();
        let next = service.next_character().unwrap();
        assert_eq!(next.character.as_deref(), Some("deep"));
        let next = service.next_character().unwrap();
        assert_eq!(next.character.as_deref(), Some("giant"));
        let prev = service.prev_character().unwrap();
        assert_eq!(prev.character.as_deref(), Some("deep"));
        let prev = service.prev_character().unwrap();
        assert_eq!(prev.character.as_deref(), Some("none"));
    }

    #[test]
    fn unsaved_edits_are_not_restored_at_startup() {
        let dir = TempDir::new();
        let mut service = open(&dir);
        service.apply_character("chipmunk").unwrap();
        service
            .set_param("fx_pitch.pitch_semitones", ParamValue::Float(-4.0))
            .unwrap();
        service
            .set_param("fx_reverb.enabled", ParamValue::Bool(true))
            .unwrap();
        assert!(service.param_values().character_modified);
        save_now(&mut service);

        let mut reopened = open(&dir);
        let values = reopened.param_values();
        assert_eq!(values.character.as_deref(), Some("chipmunk"));
        assert!(!values.character_modified);
        assert_eq!(
            values.values["fx_pitch.pitch_semitones"],
            ParamValue::Float(12.0)
        );
        assert_eq!(values.values["fx_reverb.enabled"], ParamValue::Bool(false));
    }

    #[test]
    fn old_settings_with_no_active_voice_and_old_character_files_still_load() {
        let dir = TempDir::new();
        let folder = data_dir(&dir).join("characters");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(
            folder.join("old.fscharacter"),
            serde_json::json!({
                "format": "fscharacter", "version": 1, "name": "Old",
                "values": { "fx_pitch.enabled": true, "fx_pitch.pitch_semitones": 2.0 },
            })
            .to_string(),
        )
        .unwrap();
        // The "custom" state of the previous version: no active voice and edited fx values.
        std::fs::write(
            data_dir(&dir).join("settings.json"),
            serde_json::json!({ "audio": {
                "character": null,
                "chain": { "fx_pitch.enabled": true, "fx_pitch.pitch_semitones": 9.0 },
            }})
            .to_string(),
        )
        .unwrap();
        let mut service = open(&dir);
        let values = service.param_values();
        assert_eq!(values.character.as_deref(), Some("none"));
        assert_eq!(values.values["fx_pitch.enabled"], ParamValue::Bool(false));
        assert!(service.characters().iter().any(|c| c.id == "user:old"));
        assert!(service.apply_character("user:old").is_ok());
    }

    #[test]
    fn shortcuts_validate_persist_and_reset() {
        let dir = TempDir::new();
        {
            let mut service = open(&dir);
            assert_eq!(service.shortcuts(), &ShortcutBindings::default());

            let custom = ShortcutBindings {
                next_character: Some("Ctrl+Alt+F2".to_owned()),
                prev_character: None,
                toggle_fx: Some("F10".to_owned()),
                hold_fx: Some("Ctrl+Shift+H".to_owned()),
                ..ShortcutBindings::default()
            };
            assert_eq!(service.set_shortcuts(custom.clone()).unwrap(), custom);
            service.apply_character("ghost").unwrap();
            service.set_fx_enabled(false).unwrap();
            save_now(&mut service);
        }

        let mut reopened = open(&dir);
        assert_eq!(
            reopened.shortcuts().next_character.as_deref(),
            Some("Ctrl+Alt+F2")
        );
        assert_eq!(reopened.shortcuts().prev_character, None);
        assert_eq!(reopened.param_values().character.as_deref(), Some("ghost"));
        assert!(!reopened.param_values().fx_enabled);

        let reset = reopened.reset_shortcuts().unwrap();
        assert_eq!(reset, ShortcutBindings::default());
    }

    #[test]
    fn preset_cycling_includes_user_presets_wraps_and_handles_empty_list() {
        let dir = TempDir::new();
        let mut service = open(&dir);
        assert_eq!(service.param_values().preset.as_deref(), Some("natural"));

        service.save_preset("Zeta").unwrap();
        service.save_preset("Alpha").unwrap();
        service.apply_preset("warm").unwrap();

        let next = service.next_preset().unwrap();
        assert_eq!(next.preset.as_deref(), Some("user:alpha"));
        let next = service.next_preset().unwrap();
        assert_eq!(next.preset.as_deref(), Some("user:zeta"));
        let wrapped = service.next_preset().unwrap();
        assert_eq!(wrapped.preset.as_deref(), Some("natural"));

        let wrapped_prev = service.prev_preset().unwrap();
        assert_eq!(wrapped_prev.preset.as_deref(), Some("user:zeta"));

        // Deleting the active preset clears `preset`; cycling picks first or last cleanly.
        service.delete_preset("user:zeta").unwrap();
        assert_eq!(service.param_values().preset, None);
        assert_eq!(
            service.prev_preset().unwrap().preset.as_deref(),
            Some("user:alpha")
        );
        service.delete_preset("user:alpha").unwrap();
        assert_eq!(
            service.next_preset().unwrap().preset.as_deref(),
            Some("natural")
        );

        // Hiding every remaining preset leaves cycling as a safe no-op.
        for id in service.list_presets() {
            service.delete_preset(id).unwrap();
        }
        assert!(service.presets().is_empty());
        assert_eq!(service.next_preset().unwrap().preset, None);
        assert_eq!(service.prev_preset().unwrap().preset, None);
    }

    #[test]
    fn toggle_module_flips_disableable_modules_and_rejects_others() {
        let mut service = AudioService::new();
        assert_eq!(
            service.param_values().values["gate.enabled"],
            ParamValue::Bool(false)
        );
        let after = service.toggle_module("gate").unwrap();
        assert_eq!(after.values["gate.enabled"], ParamValue::Bool(true));
        let after = service.toggle_module("gate").unwrap();
        assert_eq!(after.values["gate.enabled"], ParamValue::Bool(false));

        assert_eq!(
            service.param_values().values["fx_autotune.enabled"],
            ParamValue::Bool(false)
        );
        let after_fx = service.toggle_module("fx_autotune").unwrap();
        assert_eq!(
            after_fx.values["fx_autotune.enabled"],
            ParamValue::Bool(true)
        );

        for invalid in ["input_gain", "output_gain", "eq.band1", "nonexistent"] {
            let err = service.toggle_module(invalid).unwrap_err();
            assert_eq!(err.code(), "audio.unknown_param", "{invalid}");
        }
    }

    #[test]
    fn toggle_character_switches_on_and_returns_to_none_when_active() {
        let mut service = AudioService::new();
        assert_eq!(service.param_values().character.as_deref(), Some("none"));

        let robot = service.toggle_character("robot").unwrap();
        assert_eq!(robot.character.as_deref(), Some("robot"));
        assert_eq!(robot.values["fx_ringmod.enabled"], ParamValue::Bool(true));

        // Toggling another character switches directly to it.
        let alien = service.toggle_character("alien").unwrap();
        assert_eq!(alien.character.as_deref(), Some("alien"));

        // Toggling the already active character returns to "none".
        let cleared = service.toggle_character("alien").unwrap();
        assert_eq!(cleared.character.as_deref(), Some("none"));
        assert_eq!(
            cleared.values["fx_ringmod.enabled"],
            ParamValue::Bool(false)
        );

        // Toggling "none" keeps "none".
        let still_none = service.toggle_character("none").unwrap();
        assert_eq!(still_none.character.as_deref(), Some("none"));

        assert_eq!(
            service.toggle_character("wizard").unwrap_err().code(),
            "audio.unknown_character"
        );
    }

    #[test]
    fn dynamic_shortcut_maps_persist_and_detect_soundboard_conflicts() {
        let dir = TempDir::new();
        let wav = crate::soundboard::test_support::write_wav(dir.path(), "ping.wav", 480);
        let mut service = open(&dir);
        let sound_id = service.soundboard_add(vec![wav]).added[0].id.clone();

        let mut custom = ShortcutBindings {
            toggle_engine: Some("Ctrl+Alt+E".to_owned()),
            ..ShortcutBindings::default()
        };
        custom
            .modules
            .insert("gate".to_owned(), "Ctrl+Alt+G".to_owned());
        custom
            .presets
            .insert("podcast".to_owned(), "Ctrl+Alt+P".to_owned());
        custom
            .characters
            .insert("robot".to_owned(), "Ctrl+Alt+R".to_owned());
        service.set_shortcuts(custom.clone()).unwrap();
        save_now(&mut service);

        // Soundboard cannot take an accelerator held by a dynamic map entry.
        for accel in ["Ctrl+Alt+G", "Ctrl+Alt+P", "Ctrl+Alt+R", "Ctrl+Alt+E"] {
            let err = service
                .soundboard_set_shortcut(&sound_id, Some(accel.to_owned()))
                .unwrap_err();
            assert_eq!(err.code(), "audio.shortcut_conflict", "{accel}");
        }

        // Dynamic map entry cannot take an accelerator held by a soundboard sound.
        service
            .soundboard_set_shortcut(&sound_id, Some("Ctrl+Alt+9".to_owned()))
            .unwrap();
        let mut conflicting = custom.clone();
        conflicting
            .modules
            .insert("eq".to_owned(), "Alt+Ctrl+9".to_owned());
        let err = service.set_shortcuts(conflicting).unwrap_err();
        assert_eq!(err.code(), "audio.shortcut_conflict");

        let reopened = open(&dir);
        assert_eq!(reopened.shortcuts(), &custom);
    }
}

#[cfg(test)]
mod soundboard_audio_service_tests {
    use super::*;
    use fs_soundboard::{PlayMode, SoundSettings};

    #[test]
    fn the_controller_works_with_the_engine_stopped_and_nothing_plays() {
        let mut service = AudioService::new();
        let buffer: fs_soundboard::SoundBuffer = vec![[0.5, 0.5]; 4_800].into();
        let controller = service.soundboard_controller();
        controller
            .load(
                1,
                buffer,
                SoundSettings {
                    mode: PlayMode::Loop,
                    ..SoundSettings::default()
                },
            )
            .unwrap();
        controller.play(1).unwrap();
        controller.stop_all().unwrap();
        assert!(service.soundboard_controller().is_loaded(1));
        assert!(!service.soundboard_playback().any_playing());
    }

    #[test]
    fn the_mix_defaults_to_no_ducking_and_no_source_monitoring() {
        let service = AudioService::new();
        let mix = service.soundboard_mix();
        assert!(!mix.duck_enabled);
        assert!(!mix.monitor_enabled);
        assert_eq!(mix.cable_gain, 1.0);
    }

    #[test]
    fn the_mix_is_clamped_and_remembered_without_an_engine() {
        let mut service = AudioService::new();
        let applied = service.set_soundboard_mix(PostChainConfig {
            cable_gain: 100.0,
            monitor_gain: f32::NAN,
            monitor_enabled: true,
            duck_enabled: true,
            duck_depth_db: 9.0,
            ..PostChainConfig::default()
        });
        assert_eq!(applied.cable_gain, fs_audio_engine::MAX_SOURCE_GAIN);
        assert_eq!(
            applied.monitor_gain,
            PostChainConfig::default().monitor_gain
        );
        assert_eq!(service.soundboard_mix(), applied);
        assert!(applied.monitor_enabled && applied.duck_enabled);
    }
}

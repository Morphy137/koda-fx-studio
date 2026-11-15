//! The application-level audio API: owns the engine, the chain handles and the settings.

use std::collections::BTreeMap;
use std::path::Path;
use std::time::{Duration, Instant, SystemTime};

use fs_audio_engine::{ENGINE_SAMPLE_RATE, Engine, PostChainConfig, list_devices};
use fs_dsp::eq::ParametricEq;
use serde_json::{Map, Value};

use crate::autosave::AutosaveTracker;
use crate::behavior::{BehaviorPatch, BehaviorSettings};
use crate::chain::{ChainHandles, build_default_chain};
use crate::chain_order::ChainOrder;
use crate::characters::{self, CharacterEntry};
use crate::error::ServiceError;
use crate::locale;
use crate::modules::{
    GATE, GATE_THRESHOLD_PARAM_ID, INPUT_GAIN_PARAM_ID, eq_band_settings, is_fx_param,
};
use crate::params::{ParamDescriptor, ParamValue, ParamValues};
use crate::presets::{self, PresetEntry, PresetKind};
use crate::registry::{ParamMap, registry};
use crate::settings::{AudioSettings, clamp_input_gain_db, clamp_monitor_gain_db};
use crate::shortcuts::ShortcutBindings;
use crate::snapshot::{AudioDevice, AudioEvent, AudioSnapshot};
use crate::soundboard_audio::{SoundboardAudio, SoundboardSource};
use crate::storage::preset_file::PresetFile;
use crate::storage::settings_file::SettingsFile;
use crate::storage::timestamp::iso8601_utc;
use crate::storage::user_characters::{
    UserCharacterInfo, UserCharacterStore, is_user_character_id,
};
use crate::storage::user_presets::{
    UserPresetInfo, UserPresetStore, export_preset_file, is_user_preset_id,
};
use crate::storage::{PendingSave, SettingsStore, StorageNotice};
use crate::ui_prefs::{self, LOCALE_KEY};
use crate::visual::VisualFrame;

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
}

/// Where the settings and the user presets live.
struct Storage {
    settings: SettingsStore,
    presets: UserPresetStore,
    soundboard: crate::soundboard::SoundboardStore,
    characters: UserCharacterStore,
}

/// What the tray menu depends on, cheap to compute and to compare.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TraySummary {
    pub running: bool,
    pub muted: bool,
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
    /// The software mute. Deliberately not persisted: a mute that survives a restart is the
    /// classic "why can nobody hear me" trap, so the application always starts unmuted.
    muted: bool,
    visualizer_enabled: bool,
    session: Option<Session>,
    /// Set when parameter values changed by something other than a `set_param` call that
    /// returned to its caller (preset applied, gate learning finished).
    params_changed: bool,
    /// When "learn silence" ended, until its result has been read back.
    gate_learn_finished_at: Option<Instant>,
    storage: Option<Storage>,
    autosave: AutosaveTracker,
    presets_revision: u64,
    /// The soundboard player controller and mix settings; they outlive engine sessions.
    soundboard_audio: SoundboardAudio,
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
        } = loaded.file;
        let mut service = Self::default();
        service.settings = audio;
        service.chain_order = chain_order;
        service.behavior = behavior;
        service.shortcuts = shortcuts;
        service.ui_prefs = ui;
        service.storage = Some(Storage {
            settings: settings_store,
            presets: UserPresetStore::new(data_dir),
            soundboard: crate::soundboard::SoundboardStore::new(data_dir),
            characters: UserCharacterStore::new(data_dir),
        });
        service.forget_a_missing_active_preset();
        service.fall_back_from_a_missing_active_character();
        (service, loaded.notices)
    }

    /// Lists the active audio endpoints.
    pub fn list_devices(&self) -> Result<Vec<AudioDevice>, ServiceError> {
        Ok(list_devices()?)
    }

    pub fn is_running(&self) -> bool {
        self.session.is_some()
    }

    pub fn settings(&self) -> AudioSettings {
        self.settings.clone()
    }

    /// Starts the engine with the current settings and chain order. Does nothing when already
    /// running.
    pub fn start(&mut self) -> Result<(), ServiceError> {
        if self.session.is_some() {
            return Ok(());
        }
        let (chain, mut handles) = build_default_chain(&self.settings, &self.chain_order)?;
        handles.set_muted(self.muted);
        handles.set_visualizer_enabled(self.visualizer_enabled);
        let source = SoundboardSource::new(self.soundboard_audio.controller.attach_player());
        let engine = Engine::start_with_source(
            self.settings.to_engine_config(),
            Box::new(chain),
            Some(Box::new(source)),
        )?;
        engine.set_post_chain_config(self.soundboard_audio.mix);
        self.session = Some(Session { engine, handles });
        Ok(())
    }

    /// Stops the engine. Does nothing when not running.
    pub fn stop(&mut self) {
        self.gate_learn_finished_at = None;
        if let Some(session) = self.session.take() {
            session.engine.stop();
        }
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
        self.touch();
        if restart {
            self.stop();
            self.start()?;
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
        if let Some(session) = &self.session {
            session.engine.set_monitor_enabled(enabled);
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
        ParamValues {
            values: self.settings.chain.clone(),
            preset: self.settings.preset.clone(),
            character: self.settings.character.clone(),
            fx_enabled: self.settings.fx_enabled,
            chain_order: self.chain_order.ids(),
        }
    }

    /// Sets one parameter. The id and the value's kind are validated, floats are clamped, and
    /// the value is applied live to the running chain (or stored for the next start). Returns
    /// the value that was stored. Changing a voice-chain parameter clears `preset`; changing an
    /// `fx_*` parameter clears `character`.
    pub fn set_param(&mut self, id: &str, value: ParamValue) -> Result<ParamValue, ServiceError> {
        let (position, value) = registry().validate(id, &value)?;
        if self.store_and_apply(position, value.clone())? {
            if is_fx_param(id) {
                self.settings.character = None;
            } else {
                self.settings.preset = None;
            }
        }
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
        let mut non_fx_changed = false;
        let mut fx_changed = false;
        let descriptors = registry().descriptors();
        let result = validated.into_iter().try_for_each(|(position, value)| {
            let changed = self.store_and_apply(position, value)?;
            if changed {
                if is_fx_param(&descriptors[position].id) {
                    fx_changed = true;
                } else {
                    non_fx_changed = true;
                }
            }
            Ok::<(), ServiceError>(())
        });
        if non_fx_changed {
            self.settings.preset = None;
        }
        if fx_changed {
            self.settings.character = None;
        }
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
    /// glitch while the signal path changes is possible) and persisted. A change clears the
    /// active preset.
    pub fn set_chain_order(&mut self, ids: &[String]) -> Result<ParamValues, ServiceError> {
        let order = ChainOrder::parse(ids)?;
        if order != self.chain_order {
            self.apply_order(order)?;
            self.settings.preset = None;
        }
        Ok(self.param_values())
    }

    /// The factory preset ids (names are localised by the UI). See [`presets`](Self::presets)
    /// for the full list including user presets.
    pub fn list_presets(&self) -> Vec<&'static str> {
        presets::list_presets()
    }

    /// Every preset the user can pick: the factory presets, then the user presets by name.
    pub fn presets(&self) -> Vec<PresetEntry> {
        let mut entries = presets::factory_entries();
        if let Some(storage) = &self.storage {
            entries.extend(storage.presets.list().into_iter().map(user_entry));
        }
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
        Ok(user_entry(created))
    }

    /// Factory character preset ids in display order (`"none"` first).
    pub fn list_characters(&self) -> &'static [&'static str] {
        characters::list_characters()
    }

    /// Every character the user can pick: the factory ones in display order, then the ones the
    /// user saved, by name.
    pub fn characters(&self) -> Vec<CharacterEntry> {
        let mut entries = characters::factory_entries();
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

    /// Applies voice character `id` (factory, or user as `user:<slug>`): modifies only `fx_*`
    /// parameters, resetting the ones the character does not set to their defaults
    /// (`enabled = false`). Leaves voice-chain parameters, `preset`, and `fx_enabled` untouched.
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
        Ok(user_character_entry(created))
    }

    /// Changes the display name of user character `id` (the id stays).
    pub fn rename_character(
        &mut self,
        id: &str,
        name: &str,
    ) -> Result<CharacterEntry, ServiceError> {
        self.ensure_user_character(id)?;
        let renamed = self
            .characters_store("rename the character")?
            .rename(id, name)?;
        self.characters_changed();
        Ok(user_character_entry(renamed))
    }

    /// Deletes user character `id`. If it was the active character, the `fx_*` values stay but
    /// no character is active any more (the "custom" state).
    pub fn delete_character(&mut self, id: &str) -> Result<(), ServiceError> {
        self.ensure_user_character(id)?;
        self.characters_store("delete the character")?.delete(id)?;
        self.characters_changed();
        if self.settings.character.as_deref() == Some(id) {
            self.settings.character = None;
        }
        Ok(())
    }

    /// Cycles to the next character (factory ones, then user ones, wrapping back to `"none"`).
    /// When no character is active, selects `"none"`.
    pub fn next_character(&mut self) -> Result<ParamValues, ServiceError> {
        self.cycle_character(1)
    }

    /// Cycles to the previous character (wrapping from `"none"` to the last user character, or
    /// `"megaphone"` when there are none). When no character is active, selects the last one.
    pub fn prev_character(&mut self) -> Result<ParamValues, ServiceError> {
        self.cycle_character(-1)
    }

    fn cycle_character(&mut self, step: isize) -> Result<ParamValues, ServiceError> {
        let ids: Vec<String> = self
            .characters()
            .into_iter()
            .map(|entry| entry.id)
            .collect();
        let current = self
            .settings
            .character
            .as_deref()
            .and_then(|current| ids.iter().position(|candidate| candidate == current));
        let target = match current {
            Some(index) => (index as isize + step).rem_euclid(ids.len() as isize) as usize,
            None if step > 0 => 0,
            None => ids.len() - 1,
        };
        let id = ids[target].clone();
        self.apply_character(&id)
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

    /// Replaces the values and order of user preset `id` with the current ones and makes it the
    /// active preset. Its name stays.
    pub fn overwrite_preset(&mut self, id: &str) -> Result<PresetEntry, ServiceError> {
        self.ensure_user_preset(id)?;
        let updated = self.presets_store("save the preset")?.overwrite(
            id,
            &self.settings.chain,
            self.chain_order.clone(),
        )?;
        self.presets_changed();
        self.settings.preset = Some(updated.id.clone());
        Ok(user_entry(updated))
    }

    /// Changes the display name of user preset `id` (the id stays).
    pub fn rename_preset(&mut self, id: &str, name: &str) -> Result<PresetEntry, ServiceError> {
        self.ensure_user_preset(id)?;
        let renamed = self.presets_store("rename the preset")?.rename(id, name)?;
        self.presets_changed();
        Ok(user_entry(renamed))
    }

    /// Deletes user preset `id`. If it was the active preset, the chain keeps its values but no
    /// preset is active any more.
    pub fn delete_preset(&mut self, id: &str) -> Result<(), ServiceError> {
        self.ensure_user_preset(id)?;
        self.presets_store("delete the preset")?.delete(id)?;
        self.presets_changed();
        if self.settings.preset.as_deref() == Some(id) {
            self.settings.preset = None;
        }
        Ok(())
    }

    /// Writes preset `id` (factory or user) to `destination`, a path the user chose.
    pub fn export_preset(&self, id: &str, destination: &Path) -> Result<(), ServiceError> {
        let preset = if presets::is_preset(id) {
            let chain = presets::resolve(id, &self.settings.chain)?;
            let name = locale::translate(FACTORY_EXPORT_LOCALE, &format!("audio.preset.{id}"));
            PresetFile::new(
                name,
                iso8601_utc(SystemTime::now()),
                &chain,
                ChainOrder::default(),
            )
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
        self.settle_gate_learning();
        if let Some(session) = &mut self.session {
            session.handles.controller.collect_garbage();
        }
        AudioSnapshot {
            running: self.session.is_some(),
            engine: self.session.as_ref().map(|session| session.engine.status()),
            settings: self.settings.without_chain(),
            meters: self
                .session
                .as_ref()
                .map(|session| session.handles.read_meters()),
            muted: self.muted,
            chain_order: self.chain_order.ids(),
            visualizer: self.visualizer_enabled,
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
            preset: self.settings.preset.clone(),
            locale: locale::normalize(stored_locale),
            presets_revision: self.presets_revision,
        }
    }

    /// Takes every pending engine event without blocking.
    pub fn drain_events(&mut self) -> Vec<AudioEvent> {
        match &self.session {
            Some(session) => session.engine.events().try_iter().collect(),
            None => Vec::new(),
        }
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
        }))
    }

    fn presets_store(&self, action: &'static str) -> Result<&UserPresetStore, ServiceError> {
        self.storage
            .as_ref()
            .map(|storage| &storage.presets)
            .ok_or_else(|| ServiceError::storage_unavailable(action))
    }

    /// Refuses factory presets for the operations that only make sense on user presets.
    fn ensure_user_preset(&self, id: &str) -> Result<(), ServiceError> {
        if presets::is_preset(id) {
            return Err(ServiceError::PresetReadOnly);
        }
        if !is_user_preset_id(id) {
            return Err(ServiceError::UnknownPreset(id.to_owned()));
        }
        Ok(())
    }

    fn characters_store(&self, action: &'static str) -> Result<&UserCharacterStore, ServiceError> {
        self.storage
            .as_ref()
            .map(|storage| &storage.characters)
            .ok_or_else(|| ServiceError::storage_unavailable(action))
    }

    /// Refuses factory characters for the operations that only make sense on user characters.
    fn ensure_user_character(&self, id: &str) -> Result<(), ServiceError> {
        if characters::is_character(id) {
            return Err(ServiceError::CharacterReadOnly);
        }
        if !is_user_character_id(id) {
            return Err(ServiceError::UnknownCharacter(id.to_owned()));
        }
        Ok(())
    }

    fn characters_changed(&mut self) {
        self.params_changed = true;
        self.touch();
    }

    /// The parameter values character `id` (factory or user) produces on the current chain.
    fn resolve_character(&self, id: &str) -> Result<ParamMap, ServiceError> {
        if characters::is_character(id) {
            return characters::resolve(id, &self.settings.chain);
        }
        let Some(storage) = self.storage.as_ref().filter(|_| is_user_character_id(id)) else {
            return Err(ServiceError::UnknownCharacter(id.to_owned()));
        };
        let file = storage.characters.load(id)?;
        Ok(characters::resolve_user(&file.values, &self.settings.chain))
    }

    /// A stored active user character whose file is gone falls back to `"none"`.
    fn fall_back_from_a_missing_active_character(&mut self) {
        let Some(storage) = &self.storage else {
            return;
        };
        let missing = self
            .settings
            .character
            .as_deref()
            .is_some_and(|id| is_user_character_id(id) && !storage.characters.exists(id));
        if missing {
            self.settings.character = Some("none".to_owned());
        }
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
            let values = presets::resolve(id, &self.settings.chain)?;
            return Ok((values, ChainOrder::default()));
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

    /// A stored active user preset whose file is gone is no longer active.
    fn forget_a_missing_active_preset(&mut self) {
        let Some(storage) = &self.storage else {
            return;
        };
        let missing = self
            .settings
            .preset
            .as_deref()
            .is_some_and(|id| is_user_preset_id(id) && !storage.presets.exists(id));
        if missing {
            self.settings.preset = None;
        }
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
            self.settings.preset = None;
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
            .set_monitor_enabled(self.settings.monitor_enabled);
        session
            .engine
            .set_monitor_gain_db(self.settings.monitor_gain_db);
    }
}

fn user_entry(info: UserPresetInfo) -> PresetEntry {
    PresetEntry {
        id: info.id,
        kind: PresetKind::User,
        name: Some(info.name),
    }
}

fn user_character_entry(info: UserCharacterInfo) -> CharacterEntry {
    CharacterEntry {
        id: info.id,
        kind: PresetKind::User,
        name: Some(info.name),
    }
}

impl Drop for AudioService {
    fn drop(&mut self) {
        self.stop();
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
        if let Some(session) = &self.session {
            session
                .engine
                .set_post_chain_config(self.soundboard_audio.mix);
        }
        self.soundboard_audio.mix
    }

    /// Reads the library, refreshing file availability without decoding audio.
    pub fn soundboard_library(&self) -> std::io::Result<crate::soundboard::SoundboardLibrary> {
        self.soundboard_store()?.read_serialized()
    }

    /// Adds an entry and persists it immediately; duplicate IDs are rejected.
    pub fn add_soundboard_entry(
        &mut self,
        entry: crate::soundboard::SoundboardEntry,
    ) -> std::io::Result<()> {
        self.soundboard_store()?.add_entry(entry)
    }

    /// Replaces an existing entry identified by its unchanged ID.
    pub fn update_soundboard_entry(
        &mut self,
        entry: crate::soundboard::SoundboardEntry,
    ) -> std::io::Result<()> {
        self.soundboard_store()?.update_entry(entry)
    }

    /// Removes an existing entry by ID.
    pub fn delete_soundboard_entry(&mut self, id: &str) -> std::io::Result<()> {
        self.soundboard_store()?.delete_entry(id)
    }

    fn soundboard_store(&self) -> std::io::Result<&crate::soundboard::SoundboardStore> {
        self.storage
            .as_ref()
            .map(|storage| &storage.soundboard)
            .ok_or_else(|| {
                std::io::Error::new(
                    std::io::ErrorKind::NotConnected,
                    "soundboard storage unavailable",
                )
            })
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
        assert_eq!(service.settings().preset, None);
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
    fn a_manual_change_clears_the_preset_but_an_identical_value_does_not() {
        let mut service = AudioService::new();
        service.apply_preset("radio").unwrap();
        let ratio = service.param_values().values["compressor.ratio"].clone();
        service.set_param("compressor.ratio", ratio).unwrap();
        assert_eq!(service.settings().preset.as_deref(), Some("radio"));
        service
            .set_param("compressor.ratio", ParamValue::Float(2.5))
            .unwrap();
        assert_eq!(service.settings().preset, None);
        assert_eq!(service.param_values().preset, None);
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
        dir.path().join("FifineStudio")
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
        assert_eq!(applied.preset, None, "the order is part of a preset");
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
    fn factory_presets_are_read_only_and_bad_ids_are_unknown() {
        let dir = TempDir::new();
        let mut service = open(&dir);
        assert_eq!(
            service.delete_preset("natural").unwrap_err().code(),
            "audio.preset_read_only"
        );
        assert_eq!(
            service.rename_preset("natural", "x").unwrap_err().code(),
            "audio.preset_read_only"
        );
        assert_eq!(
            service.overwrite_preset("natural").unwrap_err().code(),
            "audio.preset_read_only"
        );
        for bad in ["user:../../x", "user:ghost", "ghost"] {
            assert_eq!(
                service.apply_preset(bad).unwrap_err().code(),
                "audio.unknown_preset",
                "{bad}"
            );
        }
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
        assert_eq!(after_char.preset, None);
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
            ParamValue::Float(7.0)
        );

        // Changing a non-FX param clears `preset` only.
        service
            .set_param("compressor.ratio", ParamValue::Float(6.0))
            .unwrap();
        let after_voice_edit = service.param_values();
        assert_eq!(after_voice_edit.preset, None);
        assert_eq!(after_voice_edit.character.as_deref(), Some("chipmunk"));

        // Re-applying preset then editing an `fx_*` param clears `character` only, and preset still matches.
        service.apply_preset("radio").unwrap();
        service
            .set_param("fx_pitch.pitch_semitones", ParamValue::Float(3.5))
            .unwrap();
        let after_fx_edit = service.param_values();
        assert_eq!(after_fx_edit.preset.as_deref(), Some("radio"));
        assert_eq!(after_fx_edit.character, None);
        assert!(service.preset_matches("radio").unwrap());

        // `set_params` touching only FX clears only `character`; touching both clears both.
        service.apply_character("demon").unwrap();
        let mut fx_only = BTreeMap::new();
        fx_only.insert("fx_reverb.mix".to_owned(), ParamValue::Float(0.1));
        let values = service.set_params(&fx_only).unwrap();
        assert_eq!(values.preset.as_deref(), Some("radio"));
        assert_eq!(values.character, None);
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
        assert_eq!(service.param_values().character, None);

        let saved = service.save_character("My Giant").unwrap();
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
    fn user_characters_are_renamed_deleted_and_factory_ones_are_read_only() {
        let dir = TempDir::new();
        let mut service = open(&dir);
        let saved = service.save_character("Mine").unwrap();
        let renamed = service.rename_character(&saved.id, "Yours").unwrap();
        assert_eq!(renamed.id, saved.id);
        assert_eq!(
            service.characters().last().unwrap().name.as_deref(),
            Some("Yours")
        );

        for id in ["none", "robot"] {
            assert_eq!(
                service.delete_character(id).unwrap_err().code(),
                "audio.character_read_only"
            );
            assert_eq!(
                service.rename_character(id, "x").unwrap_err().code(),
                "audio.character_read_only"
            );
        }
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

        // Deleting the active character keeps the fx values but clears the active id.
        assert_eq!(
            service.param_values().character.as_deref(),
            Some("user:mine")
        );
        service.delete_character("user:mine").unwrap();
        assert_eq!(service.param_values().character, None);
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
        assert_eq!(next.character.as_deref(), Some("chipmunk"));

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

        // When manual FX edit cleared character, `next_character` goes to `none`.
        service
            .set_param("fx_ringmod.mix", ParamValue::Float(0.2))
            .unwrap();
        assert_eq!(service.param_values().character, None);
        assert_eq!(
            service.next_character().unwrap().character.as_deref(),
            Some("none")
        );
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
}

#[cfg(test)]
mod soundboard_service_tests {
    use super::*;
    use crate::soundboard::SoundboardEntry;
    use crate::storage::atomic_file::test_support::TempDir;

    #[test]
    fn library_crud_persists_and_refreshes_availability() {
        let dir = TempDir::new();
        let mut service = AudioService::open(dir.path()).0;
        let entry = SoundboardEntry {
            id: "a".into(),
            name: "Sound".into(),
            path: dir.path().join("missing.wav"),
            available: true,
            ..Default::default()
        };
        service.add_soundboard_entry(entry.clone()).unwrap();
        let mut entry = service.soundboard_library().unwrap().entries.remove(0);
        assert!(!entry.available);
        entry.name = "Edited".into();
        service.update_soundboard_entry(entry).unwrap();
        let mut reopened = AudioService::open(dir.path()).0;
        assert_eq!(
            reopened.soundboard_library().unwrap().entries[0].name,
            "Edited"
        );
        reopened.delete_soundboard_entry("a").unwrap();
        assert!(service.soundboard_library().unwrap().entries.is_empty());
    }
}

#[cfg(test)]
mod soundboard_service_safety_tests {
    use super::*;
    use crate::soundboard::SoundboardEntry;
    use crate::storage::atomic_file::test_support::TempDir;
    use std::io::ErrorKind;

    fn entry(id: &str) -> SoundboardEntry {
        SoundboardEntry {
            id: id.into(),
            name: "Sound".into(),
            path: "missing.wav".into(),
            ..Default::default()
        }
    }

    #[test]
    fn invalid_entries_and_duplicate_ids_leave_disk_unchanged() {
        let dir = TempDir::new();
        let mut service = AudioService::open(dir.path()).0;
        service.add_soundboard_entry(entry("ok")).unwrap();
        let path = dir.path().join("soundboard.json");
        let original = std::fs::read(&path).unwrap();
        let mut invalid = vec![];
        let mut e = entry("");
        e.id = "  ".into();
        invalid.push(e);
        let mut e = entry("b");
        e.name.clear();
        invalid.push(e);
        let mut e = entry("b");
        e.path.clear();
        invalid.push(e);
        let mut e = entry("b");
        e.volume = f32::NAN;
        invalid.push(e);
        let mut e = entry("b");
        e.volume = -0.1;
        invalid.push(e);
        let mut e = entry("b");
        e.trim_start = -1.0;
        invalid.push(e);
        let mut e = entry("b");
        e.trim_end = Some(0.0);
        invalid.push(e);
        let mut e = entry("b");
        e.mode = "invalid".into();
        invalid.push(e);
        for e in invalid {
            assert_eq!(
                service.add_soundboard_entry(e).unwrap_err().kind(),
                ErrorKind::InvalidInput
            );
        }
        assert_eq!(
            service
                .add_soundboard_entry(entry("ok"))
                .unwrap_err()
                .kind(),
            ErrorKind::AlreadyExists
        );
        assert_eq!(
            service
                .update_soundboard_entry(entry("absent"))
                .unwrap_err()
                .kind(),
            ErrorKind::NotFound
        );
        assert_eq!(
            service
                .delete_soundboard_entry("absent")
                .unwrap_err()
                .kind(),
            ErrorKind::NotFound
        );
        assert_eq!(std::fs::read(path).unwrap(), original);
    }

    #[test]
    fn unreadable_library_is_preserved_by_service_mutations() {
        let dir = TempDir::new();
        let path = dir.path().join("soundboard.json");
        let mut service = AudioService::open(dir.path()).0;
        for bytes in [
            br#"{broken"#.as_slice(),
            br#"{"schema_version":99,"entries":[]}"#.as_slice(),
        ] {
            std::fs::write(&path, bytes).unwrap();
            assert_eq!(
                service.soundboard_library().unwrap_err().kind(),
                ErrorKind::InvalidData
            );
            assert_eq!(
                service.add_soundboard_entry(entry("a")).unwrap_err().kind(),
                ErrorKind::InvalidData
            );
            assert_eq!(std::fs::read(&path).unwrap(), bytes);
        }
    }

    #[test]
    fn concurrent_services_do_not_lose_updates() {
        let dir = TempDir::new();
        let mut threads = Vec::new();
        for index in 0..16 {
            let path = dir.path().to_owned();
            threads.push(std::thread::spawn(move || {
                let mut service = AudioService::open(&path).0;
                service
                    .add_soundboard_entry(entry(&index.to_string()))
                    .unwrap();
            }));
        }
        for thread in threads {
            thread.join().unwrap();
        }
        let library = AudioService::open(dir.path())
            .0
            .soundboard_library()
            .unwrap();
        assert_eq!(library.entries.len(), 16);
        for index in 0..16 {
            assert!(library.entries.iter().any(|e| e.id == index.to_string()));
        }
    }

    #[test]
    fn service_without_storage_reports_unavailable() {
        let mut service = AudioService::new();
        assert_eq!(
            service.soundboard_library().unwrap_err().kind(),
            ErrorKind::NotConnected
        );
        assert_eq!(
            service.add_soundboard_entry(entry("x")).unwrap_err().kind(),
            ErrorKind::NotConnected
        );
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

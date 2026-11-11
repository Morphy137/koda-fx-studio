//! The application-level audio API: owns the engine, the chain handles and the settings.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use fs_audio_engine::{ENGINE_SAMPLE_RATE, Engine, list_devices};
use fs_dsp::eq::ParametricEq;

use crate::chain::{ChainHandles, build_default_chain};
use crate::error::ServiceError;
use crate::modules::{GATE, GATE_THRESHOLD_PARAM_ID, INPUT_GAIN_PARAM_ID, eq_band_settings};
use crate::params::{ParamDescriptor, ParamValue, ParamValues};
use crate::presets;
use crate::registry::registry;
use crate::settings::{AudioSettings, clamp_input_gain_db, clamp_monitor_gain_db};
use crate::snapshot::{AudioDevice, AudioEvent, AudioSnapshot};

/// Time the audio thread is given to publish the threshold after a "learn silence" run ends
/// (it applies the result at the start of its next block, a few milliseconds later).
const GATE_LEARN_SETTLE: Duration = Duration::from_millis(100);
/// Most frequencies one `eq_response` call evaluates; extra ones are ignored.
const MAX_EQ_RESPONSE_POINTS: usize = 4_096;

/// A running engine together with the handles that control its chain.
struct Session {
    engine: Engine,
    handles: ChainHandles,
}

/// Audio control for the whole application. Not real-time: use it from control code only.
#[derive(Default)]
pub struct AudioService {
    settings: AudioSettings,
    session: Option<Session>,
    /// Set when parameter values changed by something other than a `set_param` call that
    /// returned to its caller (preset applied, gate learning finished).
    params_changed: bool,
    /// When "learn silence" ended, until its result has been read back.
    gate_learn_finished_at: Option<Instant>,
}

impl AudioService {
    pub fn new() -> Self {
        Self::default()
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

    /// Starts the engine with the current settings. Does nothing when already running.
    pub fn start(&mut self) -> Result<(), ServiceError> {
        if self.session.is_some() {
            return Ok(());
        }
        let (chain, handles) = build_default_chain(&self.settings)?;
        let engine = Engine::start(self.settings.to_engine_config(), Box::new(chain))?;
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
        next.input_gain_db = self.settings.input_gain_db;
        let restart = self.session.is_some() && self.settings.requires_restart(&next);
        if restart {
            next.to_engine_config().validate()?;
        }
        self.settings = next;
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

    pub fn set_monitor_enabled(&mut self, enabled: bool) {
        self.settings.monitor_enabled = enabled;
        if let Some(session) = &self.session {
            session.engine.set_monitor_enabled(enabled);
        }
    }

    pub fn set_monitor_gain_db(&mut self, gain_db: f32) {
        self.settings.monitor_gain_db = clamp_monitor_gain_db(gain_db);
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

    /// Static metadata of every parameter, in chain order. Identical whether or not the engine
    /// runs.
    pub fn describe_params(&self) -> Vec<ParamDescriptor> {
        registry().descriptors().to_vec()
    }

    /// The current value of every parameter.
    pub fn param_values(&mut self) -> ParamValues {
        self.settle_gate_learning();
        ParamValues {
            values: self.settings.chain.clone(),
            preset: self.settings.preset.clone(),
        }
    }

    /// Sets one parameter. The id and the value's kind are validated, floats are clamped, and
    /// the value is applied live to the running chain (or stored for the next start). Returns
    /// the value that was stored. A change clears the active preset.
    pub fn set_param(&mut self, id: &str, value: ParamValue) -> Result<ParamValue, ServiceError> {
        let (position, value) = registry().validate(id, &value)?;
        if self.store_and_apply(position, value.clone())? {
            self.settings.preset = None;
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
        let mut changed = false;
        let result = validated.into_iter().try_for_each(|(position, value)| {
            changed |= self.store_and_apply(position, value)?;
            Ok::<(), ServiceError>(())
        });
        if changed {
            self.settings.preset = None;
        }
        self.sync_input_gain_mirror();
        result?;
        Ok(self.param_values())
    }

    /// The ids of the factory presets; names are localised by the UI.
    pub fn list_presets(&self) -> Vec<&'static str> {
        presets::list_presets()
    }

    /// Applies a factory preset: every parameter except the input gain takes the preset's value
    /// (or its default), live when the engine runs. Flags a parameter change for the UI.
    pub fn apply_preset(&mut self, id: &str) -> Result<ParamValues, ServiceError> {
        let values = presets::resolve(id, &self.settings.chain)?;
        for (position, descriptor) in registry().descriptors().iter().enumerate() {
            if let Some(value) = values.get(&descriptor.id) {
                self.store_and_apply(position, value.clone())?;
            }
        }
        self.settings.preset = Some(id.to_owned());
        self.sync_input_gain_mirror();
        self.params_changed = true;
        Ok(self.param_values())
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
        }
    }

    /// Takes every pending engine event without blocking.
    pub fn drain_events(&mut self) -> Vec<AudioEvent> {
        match &self.session {
            Some(session) => session.engine.events().try_iter().collect(),
            None => Vec::new(),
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

impl Drop for AudioService {
    fn drop(&mut self) {
        self.stop();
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
        let (_chain, handles) = build_default_chain(&service.settings()).unwrap();
        let position = registry().position("gate.threshold_db").unwrap();
        assert_eq!(handles.read(position), Some(ParamValue::Float(-55.0)));
        let (_chain, default_handles) = build_default_chain(&AudioSettings::default()).unwrap();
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
}

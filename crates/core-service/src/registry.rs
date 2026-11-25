//! The static parameter registry: descriptors, defaults, validation and sanitising of value maps.
//!
//! It is derived once from a throw-away assembly of the modules (see [`crate::modules`]), so the
//! ranges and defaults it publishes are exactly those of the DSP handles.

use std::collections::{BTreeMap, HashMap};
use std::sync::OnceLock;

use crate::error::ServiceError;
use crate::modules::assemble;
use crate::params::{ParamDescriptor, ParamValue};

/// A complete map from parameter id to value.
pub type ParamMap = BTreeMap<String, ParamValue>;

pub(crate) struct Registry {
    descriptors: Vec<ParamDescriptor>,
    positions: HashMap<String, usize>,
}

/// The registry of the application.
pub(crate) fn registry() -> &'static Registry {
    static REGISTRY: OnceLock<Registry> = OnceLock::new();
    REGISTRY.get_or_init(|| Registry::from_descriptors(assemble().descriptors))
}

impl Registry {
    fn from_descriptors(descriptors: Vec<ParamDescriptor>) -> Self {
        let positions = descriptors
            .iter()
            .enumerate()
            .map(|(position, descriptor)| (descriptor.id.clone(), position))
            .collect();
        Self {
            descriptors,
            positions,
        }
    }

    pub(crate) fn descriptors(&self) -> &[ParamDescriptor] {
        &self.descriptors
    }

    /// Position of `id` in the table, which is also its index in a chain's targets.
    pub(crate) fn position(&self, id: &str) -> Result<usize, ServiceError> {
        self.positions
            .get(id)
            .copied()
            .ok_or_else(|| ServiceError::UnknownParam(id.to_owned()))
    }

    /// Validates a request: the parameter must exist and the value fit its kind. Returns the
    /// table position and the value to store (floats clamped).
    pub(crate) fn validate(
        &self,
        id: &str,
        value: &ParamValue,
    ) -> Result<(usize, ParamValue), ServiceError> {
        let position = self.position(id)?;
        let coerced = self.descriptors[position].coerce(value)?;
        Ok((position, coerced))
    }

    /// The DSP default of every parameter.
    pub(crate) fn defaults(&self) -> ParamMap {
        self.descriptors
            .iter()
            .map(|descriptor| (descriptor.id.clone(), descriptor.default.clone()))
            .collect()
    }

    /// A complete, valid map built from `values`: unknown ids are dropped, missing or malformed
    /// entries take their default, floats are clamped into range.
    pub(crate) fn sanitize(&self, values: &ParamMap) -> ParamMap {
        self.descriptors
            .iter()
            .map(|descriptor| {
                let value = values
                    .get(&descriptor.id)
                    .and_then(|value| descriptor.coerce(value).ok())
                    .unwrap_or_else(|| descriptor.default.clone());
                (descriptor.id.clone(), value)
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use fs_dsp::eq::EQ_BAND_COUNT;

    use super::*;
    use crate::modules::MODULES;
    use crate::params::{ParamKind, ParamTarget};

    #[test]
    fn ids_are_unique_and_prefixed_by_their_module() {
        let descriptors = registry().descriptors();
        let ids: HashSet<&str> = descriptors.iter().map(|d| d.id.as_str()).collect();
        assert_eq!(ids.len(), descriptors.len());
        let modules: HashSet<&str> = MODULES.iter().map(|info| info.id).collect();
        for descriptor in descriptors {
            assert!(modules.contains(descriptor.module.as_str()));
            assert!(
                descriptor
                    .id
                    .starts_with(&format!("{}.", descriptor.module))
            );
            assert!(descriptor.id.ends_with(&descriptor.name));
        }
    }

    #[test]
    fn every_module_is_registered_and_switchable_ones_have_an_enabled_param() {
        for info in MODULES {
            let enabled_id = format!("{}.enabled", info.id);
            let has_params = registry()
                .descriptors()
                .iter()
                .any(|descriptor| descriptor.module == info.id);
            assert!(has_params, "{} has no parameters", info.id);
            assert_eq!(
                registry().position(&enabled_id).is_ok(),
                info.can_be_disabled,
                "{enabled_id}"
            );
        }
    }

    #[test]
    fn equaliser_bands_are_all_reachable() {
        for band in 1..=EQ_BAND_COUNT {
            for name in ["enabled", "kind", "frequency_hz", "gain_db", "q"] {
                let id = format!("eq.band{band}.{name}");
                assert!(registry().position(&id).is_ok(), "{id}");
            }
        }
    }

    #[test]
    fn the_known_parameters_are_all_listed() {
        let expected = [
            "input_gain.gain_db",
            "denoise.enabled",
            "denoise.engine",
            "denoise.mix",
            "denoise.attenuation_limit_db",
            "gate.enabled",
            "gate.threshold_db",
            "gate.hysteresis_db",
            "gate.ratio",
            "gate.range_db",
            "gate.attack_ms",
            "gate.hold_ms",
            "gate.release_ms",
            "eq.enabled",
            "compressor.enabled",
            "compressor.threshold_db",
            "compressor.ratio",
            "compressor.knee_db",
            "compressor.attack_ms",
            "compressor.release_ms",
            "compressor.makeup_db",
            "compressor.auto_makeup",
            "compressor.mix",
            "deesser.enabled",
            "deesser.frequency_hz",
            "deesser.threshold_db",
            "deesser.ratio",
            "deesser.range_db",
            "deesser.attack_ms",
            "deesser.release_ms",
            "deesser.listen",
            "saturation.enabled",
            "saturation.drive_db",
            "saturation.mix",
            "saturation.output_db",
            "saturation.character",
            "limiter.enabled",
            "limiter.ceiling_db",
            "limiter.release_ms",
            "output_gain.gain_db",
        ];
        for id in expected {
            assert!(registry().position(id).is_ok(), "{id}");
        }
    }

    #[test]
    fn descriptors_match_the_dsp_handles() {
        let assembly = assemble();
        for (descriptor, target) in assembly.descriptors.iter().zip(&assembly.targets) {
            match target {
                ParamTarget::Float(param) => {
                    assert_eq!(descriptor.kind, ParamKind::Float);
                    assert!(descriptor.min >= param.min(), "{}", descriptor.id);
                    assert!(descriptor.max <= param.max(), "{}", descriptor.id);
                    assert!(descriptor.min < descriptor.max, "{}", descriptor.id);
                    let default = descriptor.default.as_float().unwrap();
                    assert!((descriptor.min..=descriptor.max).contains(&default));
                }
                ParamTarget::Bool(param) => {
                    assert_eq!(descriptor.kind, ParamKind::Bool);
                    assert_eq!(descriptor.default, ParamValue::Bool(param.get()));
                }
                ParamTarget::Choice { options, get, .. } => {
                    assert_eq!(descriptor.kind, ParamKind::Choice);
                    assert_eq!(descriptor.options, *options);
                    assert_eq!(
                        descriptor.default.as_choice(),
                        Some(options[get()]),
                        "{}",
                        descriptor.id
                    );
                }
                ParamTarget::DynamicChoice => {
                    assert_eq!(descriptor.kind, ParamKind::Choice, "{}", descriptor.id);
                    assert!(descriptor.options.is_empty(), "{}", descriptor.id);
                    assert!(
                        descriptor.default.as_choice().is_some(),
                        "{}",
                        descriptor.id
                    );
                }
                ParamTarget::Enabled(_) => assert_eq!(descriptor.kind, ParamKind::Bool),
            }
        }
    }

    #[test]
    fn deesser_ranges_equal_the_dsp_handles() {
        let params = fs_dsp::deesser::DeEsserParams::new();
        let floats = [
            ("frequency_hz", &params.frequency_hz),
            ("threshold_db", &params.threshold_db),
            ("ratio", &params.ratio),
            ("range_db", &params.range_db),
            ("attack_ms", &params.attack_ms),
            ("release_ms", &params.release_ms),
        ];
        for (name, handle) in floats {
            let id = format!("deesser.{name}");
            let descriptor = &registry().descriptors()[registry().position(&id).unwrap()];
            assert_eq!(descriptor.min, handle.min(), "{id}");
            assert_eq!(descriptor.max, handle.max(), "{id}");
            assert_eq!(descriptor.default, ParamValue::Float(handle.get()), "{id}");
        }
        let listen = &registry().descriptors()[registry().position("deesser.listen").unwrap()];
        assert_eq!(listen.kind, ParamKind::Bool);
        assert_eq!(listen.default, ParamValue::Bool(params.listen.get()));
    }

    #[test]
    fn the_loudness_tap_registers_no_parameters() {
        assert!(
            registry()
                .descriptors()
                .iter()
                .all(|descriptor| !descriptor.id.contains("loudness"))
        );
    }

    #[test]
    fn only_the_gain_stages_narrow_the_dsp_range() {
        let assembly = assemble();
        for (descriptor, target) in assembly.descriptors.iter().zip(&assembly.targets) {
            let ParamTarget::Float(param) = target else {
                continue;
            };
            let narrowed = descriptor.min != param.min() || descriptor.max != param.max();
            assert_eq!(
                narrowed,
                descriptor.name == "gain_db" && descriptor.module.ends_with("_gain")
            );
        }
    }

    #[test]
    fn the_registry_is_deterministic_across_assemblies() {
        assert_eq!(registry().descriptors(), assemble().descriptors.as_slice());
    }

    #[test]
    fn validate_reports_unknown_ids_and_bad_values_with_stable_codes() {
        let unknown = registry()
            .validate("nope.nothing", &ParamValue::Float(0.0))
            .unwrap_err();
        assert_eq!(unknown.code(), "audio.unknown_param");
        let wrong_type = registry()
            .validate("compressor.ratio", &ParamValue::Bool(true))
            .unwrap_err();
        assert_eq!(wrong_type.code(), "audio.invalid_param_value");
    }

    #[test]
    fn sanitize_drops_unknown_fills_missing_and_clamps() {
        let mut values = ParamMap::new();
        values.insert("nope.nothing".to_owned(), ParamValue::Float(1.0));
        values.insert("compressor.ratio".to_owned(), ParamValue::Float(500.0));
        values.insert("compressor.knee_db".to_owned(), ParamValue::Bool(true));
        values.insert(
            "saturation.character".to_owned(),
            ParamValue::Choice("fuzz".to_owned()),
        );
        let clean = registry().sanitize(&values);
        assert_eq!(clean.len(), registry().descriptors().len());
        assert!(!clean.contains_key("nope.nothing"));
        let ratio = registry().validate("compressor.ratio", &ParamValue::Float(500.0));
        assert_eq!(clean["compressor.ratio"], ratio.unwrap().1);
        let defaults = registry().defaults();
        assert_eq!(clean["compressor.knee_db"], defaults["compressor.knee_db"]);
        assert_eq!(
            clean["saturation.character"],
            defaults["saturation.character"]
        );
        assert_eq!(clean["gate.hold_ms"], defaults["gate.hold_ms"]);
    }

    #[test]
    fn dynamic_choice_params_validate_plain_ids_and_sanitize_bad_values() {
        assert!(
            registry()
                .validate(
                    "fx_ir_reverb.ir",
                    &ParamValue::Choice("big_hall-2".to_owned())
                )
                .is_ok()
        );
        assert!(
            registry()
                .validate(
                    "fx_ir_reverb.ir",
                    &ParamValue::Choice("../escape".to_owned())
                )
                .is_err()
        );
        let mut values = ParamMap::new();
        values.insert(
            "fx_ir_reverb.ir".to_owned(),
            ParamValue::Choice("church_1".to_owned()),
        );
        assert_eq!(
            registry().sanitize(&values)["fx_ir_reverb.ir"],
            ParamValue::Choice("church_1".to_owned())
        );
        values.insert(
            "fx_ir_reverb.ir".to_owned(),
            ParamValue::Choice("Bad Id!".to_owned()),
        );
        assert_eq!(
            registry().sanitize(&values)["fx_ir_reverb.ir"],
            registry().defaults()["fx_ir_reverb.ir"]
        );
    }
}

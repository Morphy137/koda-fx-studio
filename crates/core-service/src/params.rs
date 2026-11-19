//! The parameter model: serialisable descriptors and values, and the lock-free targets they drive.
//!
//! Every controllable value of the voice chain is one entry of a table built in
//! [`crate::modules`]. An entry pairs a [`ParamDescriptor`] (static metadata for the UI) with a
//! [`ParamTarget`] (the DSP handle, or the bypass flag of a module, that the value is written to).
//! Ranges and defaults come from the DSP handles themselves, never from literals here.

use std::collections::BTreeMap;

use fs_dsp::chain::ProcessorId;
use fs_dsp::param::{BoolParam, FloatParam};
use serde::{Deserialize, Serialize};

use crate::error::ServiceError;

/// Name of the per-module on/off parameter (`<module>.enabled`).
pub const ENABLED_PARAM_NAME: &str = "enabled";

/// The data type of a parameter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ParamKind {
    Float,
    Bool,
    Choice,
}

/// The unit a float parameter is expressed in. `Percent` values are fractions (`0..=1`) that the
/// UI shows multiplied by 100.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ParamUnit {
    Db,
    Ms,
    Hz,
    Ratio,
    Percent,
    #[serde(rename = "none")]
    Unitless,
}

/// A parameter value. Serialised untagged: a JSON number, boolean or string.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ParamValue {
    Float(f32),
    Bool(bool),
    /// The id of one of the descriptor's options.
    Choice(String),
}

impl ParamValue {
    pub fn kind(&self) -> ParamKind {
        match self {
            Self::Float(_) => ParamKind::Float,
            Self::Bool(_) => ParamKind::Bool,
            Self::Choice(_) => ParamKind::Choice,
        }
    }

    pub fn as_float(&self) -> Option<f32> {
        match self {
            Self::Float(value) => Some(*value),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(value) => Some(*value),
            _ => None,
        }
    }

    pub fn as_choice(&self) -> Option<&str> {
        match self {
            Self::Choice(value) => Some(value),
            _ => None,
        }
    }
}

/// Static metadata of one parameter, for generating controls.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ParamDescriptor {
    /// Stable id, e.g. `compressor.threshold_db` or `eq.band3.gain_db`.
    pub id: String,
    /// Id of the module the parameter belongs to (`compressor`, `eq`, ...).
    pub module: String,
    /// Sub-group inside the module (`band3` for the equaliser bands), if any.
    pub group: Option<String>,
    /// The id without its module and group prefix (`threshold_db`, `gain_db`, ...).
    pub name: String,
    pub kind: ParamKind,
    pub unit: ParamUnit,
    /// Lower bound; meaningful for floats only (0 otherwise).
    pub min: f32,
    /// Upper bound; meaningful for floats only (0 otherwise).
    pub max: f32,
    pub default: ParamValue,
    /// The ids of the allowed values; choices only (empty otherwise).
    pub options: Vec<String>,
    /// Granularity of a float measured from `min` (`1.0` = whole numbers); `None` = continuous.
    pub step: Option<f32>,
}

/// Longest identifier accepted by a service-managed dynamic choice parameter.
const MAX_DYNAMIC_CHOICE_ID_BYTES: usize = 64;

/// True when `id` is a valid plain choice id (`1..=64` ASCII chars in `a..=z`, `0..=9`, `_`, `-`).
fn is_valid_dynamic_choice_id(id: &str) -> bool {
    (1..=MAX_DYNAMIC_CHOICE_ID_BYTES).contains(&id.len())
        && id
            .bytes()
            .all(|byte| matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'_' | b'-'))
}

impl ParamDescriptor {
    /// Checks `value` against this descriptor: the kind must match, floats are clamped into the
    /// range, choices must be one of the options (or a valid plain id when `options` is empty).
    /// Returns the value to store.
    pub(crate) fn coerce(&self, value: &ParamValue) -> Result<ParamValue, ServiceError> {
        match (self.kind, value) {
            (ParamKind::Float, ParamValue::Float(number)) if number.is_nan() => {
                Err(self.invalid("the value is not a number"))
            }
            (ParamKind::Float, ParamValue::Float(number)) => Ok(ParamValue::Float(
                self.snap(number.clamp(self.min, self.max)),
            )),
            (ParamKind::Bool, ParamValue::Bool(_)) => Ok(value.clone()),
            (ParamKind::Choice, ParamValue::Choice(option)) => {
                if self.options.is_empty() {
                    if is_valid_dynamic_choice_id(option) {
                        Ok(value.clone())
                    } else {
                        Err(self.invalid("the choice id is invalid"))
                    }
                } else if self.options.iter().any(|candidate| candidate == option) {
                    Ok(value.clone())
                } else {
                    Err(self.invalid("the option does not exist"))
                }
            }
            _ => Err(self.invalid("the value has the wrong type")),
        }
    }

    /// Rounds `value` to the nearest step counted from `min`; continuous parameters are unchanged.
    fn snap(&self, value: f32) -> f32 {
        match self.step {
            Some(step) if step > 0.0 => {
                (self.min + ((value - self.min) / step).round() * step).clamp(self.min, self.max)
            }
            _ => value,
        }
    }

    fn invalid(&self, reason: &'static str) -> ServiceError {
        ServiceError::InvalidParamValue {
            id: self.id.clone(),
            reason,
        }
    }
}

/// The current value of every parameter, the preset they came from (if still untouched) and the
/// order of the reorderable modules.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ParamValues {
    pub values: BTreeMap<String, ParamValue>,
    /// The active preset (a factory id or `user:<slug>`); `None` when none is active, e.g. after
    /// it was deleted. Editing the voice chain keeps it and sets `preset_modified` instead.
    pub preset: Option<String>,
    /// True while the voice chain values or the module order differ from what the active preset
    /// has saved.
    pub preset_modified: bool,
    /// The active voice character (a factory id including `"none"`, or `user:<slug>`). Editing an
    /// `fx_*` parameter keeps it and sets `character_modified` instead.
    pub character: Option<String>,
    /// True while the `fx_*` values differ from what the active character has saved.
    pub character_modified: bool,
    /// Master switch for all voice-FX modules; `false` bypasses FX slots without editing `fx_*.enabled`.
    pub fx_enabled: bool,
    /// The seven reorderable module ids, first to last.
    pub chain_order: Vec<String>,
}

/// What a parameter writes to.
pub(crate) enum ParamTarget {
    Float(FloatParam),
    Bool(BoolParam),
    Choice {
        options: &'static [&'static str],
        get: Box<dyn Fn() -> usize + Send>,
        set: Box<dyn Fn(usize) + Send>,
    },
    /// Service-managed string choice (loaded/synced off the audio thread); not readable from DSP.
    DynamicChoice,
    /// The module's on/off switch: the inverse of the chain's bypass flag.
    Enabled(ProcessorId),
}

impl ParamTarget {
    /// The value currently held by the DSP handle. `None` for module switches and service-managed
    /// dynamic choices, whose state does not live in a readable DSP handle.
    pub(crate) fn read(&self) -> Option<ParamValue> {
        match self {
            Self::Float(param) => Some(ParamValue::Float(param.get())),
            Self::Bool(param) => Some(ParamValue::Bool(param.get())),
            Self::Choice { options, get, .. } => options
                .get(get())
                .map(|option| ParamValue::Choice((*option).to_owned())),
            Self::DynamicChoice | Self::Enabled(_) => None,
        }
    }
}

/// Collects descriptors and targets while the modules are assembled.
pub(crate) struct ParamTableBuilder {
    module: &'static str,
    group: Option<String>,
    descriptors: Vec<ParamDescriptor>,
    targets: Vec<ParamTarget>,
}

impl ParamTableBuilder {
    pub(crate) fn new() -> Self {
        Self {
            module: "",
            group: None,
            descriptors: Vec::new(),
            targets: Vec::new(),
        }
    }

    /// Starts a module; parameters added next belong to it.
    pub(crate) fn module(&mut self, module: &'static str) {
        self.module = module;
        self.group = None;
    }

    /// Sets (or clears) the sub-group of the parameters added next.
    pub(crate) fn group(&mut self, group: Option<String>) {
        self.group = group;
    }

    /// The module's on/off switch with an explicit default state.
    pub(crate) fn enabled_with_default(&mut self, processor: ProcessorId, default: bool) {
        self.push(
            ENABLED_PARAM_NAME,
            ParamKind::Bool,
            ParamUnit::Unitless,
            (0.0, 0.0),
            ParamValue::Bool(default),
            &[],
            ParamTarget::Enabled(processor),
        );
    }

    /// A float whose range and default are those of `param`.
    pub(crate) fn float(&mut self, name: &str, unit: ParamUnit, param: &FloatParam) {
        self.float_limited(name, unit, param, param.min(), param.max());
    }

    /// A float restricted to `min..=max` inside the range of `param` (a narrower UI range).
    pub(crate) fn float_limited(
        &mut self,
        name: &str,
        unit: ParamUnit,
        param: &FloatParam,
        min: f32,
        max: f32,
    ) {
        let (min, max) = (min.max(param.min()), max.min(param.max()));
        self.push(
            name,
            ParamKind::Float,
            unit,
            (min, max),
            ParamValue::Float(param.get().clamp(min, max)),
            &[],
            ParamTarget::Float(param.clone()),
        );
    }

    /// A float that only takes whole multiples of `step` above its minimum (band counts).
    pub(crate) fn float_stepped(
        &mut self,
        name: &str,
        unit: ParamUnit,
        param: &FloatParam,
        step: f32,
    ) {
        self.float(name, unit, param);
        if let Some(descriptor) = self.descriptors.last_mut() {
            descriptor.step = Some(step);
        }
    }

    pub(crate) fn boolean(&mut self, name: &str, param: &BoolParam) {
        self.push(
            name,
            ParamKind::Bool,
            ParamUnit::Unitless,
            (0.0, 0.0),
            ParamValue::Bool(param.get()),
            &[],
            ParamTarget::Bool(param.clone()),
        );
    }

    /// A choice among `options`; `get` and `set` convert between an option index and the handle.
    pub(crate) fn choice(
        &mut self,
        name: &str,
        options: &'static [&'static str],
        get: impl Fn() -> usize + Send + 'static,
        set: impl Fn(usize) + Send + 'static,
    ) {
        let default = options.get(get()).copied().unwrap_or_default().to_owned();
        self.push(
            name,
            ParamKind::Choice,
            ParamUnit::Unitless,
            (0.0, 0.0),
            ParamValue::Choice(default),
            options,
            ParamTarget::Choice {
                options,
                get: Box::new(get),
                set: Box::new(set),
            },
        );
    }

    /// A service-managed string choice whose allowed ids are not statically enumerated.
    pub(crate) fn dynamic_choice(&mut self, name: &str, default: &str) {
        self.push(
            name,
            ParamKind::Choice,
            ParamUnit::Unitless,
            (0.0, 0.0),
            ParamValue::Choice(default.to_owned()),
            &[],
            ParamTarget::DynamicChoice,
        );
    }

    pub(crate) fn finish(self) -> (Vec<ParamDescriptor>, Vec<ParamTarget>) {
        (self.descriptors, self.targets)
    }

    #[allow(clippy::too_many_arguments)]
    fn push(
        &mut self,
        name: &str,
        kind: ParamKind,
        unit: ParamUnit,
        (min, max): (f32, f32),
        default: ParamValue,
        options: &[&str],
        target: ParamTarget,
    ) {
        let id = match &self.group {
            Some(group) => format!("{}.{group}.{name}", self.module),
            None => format!("{}.{name}", self.module),
        };
        self.descriptors.push(ParamDescriptor {
            id,
            module: self.module.to_owned(),
            group: self.group.clone(),
            name: name.to_owned(),
            kind,
            unit,
            min,
            max,
            default,
            options: options.iter().map(|option| (*option).to_owned()).collect(),
            step: None,
        });
        self.targets.push(target);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn float_descriptor() -> ParamDescriptor {
        ParamDescriptor {
            id: "x.y".to_owned(),
            module: "x".to_owned(),
            group: None,
            name: "y".to_owned(),
            kind: ParamKind::Float,
            unit: ParamUnit::Db,
            min: -10.0,
            max: 10.0,
            default: ParamValue::Float(0.0),
            options: Vec::new(),
            step: None,
        }
    }

    #[test]
    fn values_serialise_untagged_and_round_trip() {
        let values = [
            (ParamValue::Float(1.5), "1.5"),
            (ParamValue::Bool(true), "true"),
            (ParamValue::Choice("peaking".to_owned()), "\"peaking\""),
        ];
        for (value, json) in values {
            assert_eq!(serde_json::to_string(&value).unwrap(), json);
            assert_eq!(serde_json::from_str::<ParamValue>(json).unwrap(), value);
        }
        let integer: ParamValue = serde_json::from_str("3").unwrap();
        assert_eq!(integer, ParamValue::Float(3.0));
    }

    #[test]
    fn coerce_clamps_floats_and_rejects_nan() {
        let descriptor = float_descriptor();
        assert_eq!(
            descriptor.coerce(&ParamValue::Float(50.0)).unwrap(),
            ParamValue::Float(10.0)
        );
        assert_eq!(
            descriptor.coerce(&ParamValue::Float(-50.0)).unwrap(),
            ParamValue::Float(-10.0)
        );
        assert!(descriptor.coerce(&ParamValue::Float(f32::NAN)).is_err());
    }

    #[test]
    fn coerce_rejects_wrong_kinds_and_unknown_options() {
        let descriptor = float_descriptor();
        assert!(descriptor.coerce(&ParamValue::Bool(true)).is_err());
        let choice = ParamDescriptor {
            kind: ParamKind::Choice,
            options: vec!["a".to_owned()],
            default: ParamValue::Choice("a".to_owned()),
            ..float_descriptor()
        };
        assert!(choice.coerce(&ParamValue::Choice("a".to_owned())).is_ok());
        assert!(choice.coerce(&ParamValue::Choice("b".to_owned())).is_err());
        assert!(choice.coerce(&ParamValue::Float(0.0)).is_err());
    }

    #[test]
    fn stepped_floats_snap_to_the_nearest_step_inside_the_range() {
        let param = FloatParam::new(24.0, 16.0, 32.0);
        let mut builder = ParamTableBuilder::new();
        builder.module("m");
        builder.float_stepped("bands", ParamUnit::Unitless, &param, 1.0);
        let (descriptors, _) = builder.finish();
        let descriptor = &descriptors[0];
        assert_eq!(descriptor.step, Some(1.0));
        let cases = [(20.4, 20.0), (20.6, 21.0), (99.0, 32.0), (-3.0, 16.0)];
        for (sent, stored) in cases {
            assert_eq!(
                descriptor.coerce(&ParamValue::Float(sent)).unwrap(),
                ParamValue::Float(stored)
            );
        }
    }

    #[test]
    fn limited_floats_never_widen_the_handle_range() {
        let param = FloatParam::new(0.0, -5.0, 5.0);
        let mut builder = ParamTableBuilder::new();
        builder.module("m");
        builder.float_limited("v", ParamUnit::Db, &param, -100.0, 3.0);
        let (descriptors, _) = builder.finish();
        assert_eq!((descriptors[0].min, descriptors[0].max), (-5.0, 3.0));
    }

    #[test]
    fn dynamic_choice_builds_empty_options_and_coerces_plain_ids() {
        let mut builder = ParamTableBuilder::new();
        builder.module("fx_ir_reverb");
        builder.dynamic_choice("ir", "none");
        let (descriptors, targets) = builder.finish();
        let descriptor = &descriptors[0];
        assert_eq!(descriptor.id, "fx_ir_reverb.ir");
        assert_eq!(descriptor.kind, ParamKind::Choice);
        assert!(descriptor.options.is_empty());
        assert_eq!(descriptor.default, ParamValue::Choice("none".to_owned()));
        assert!(matches!(targets[0], ParamTarget::DynamicChoice));
        assert_eq!(targets[0].read(), None);

        let max_len_id = "a".repeat(64);
        for valid in ["none", "big_hall", "room-01_v2", max_len_id.as_str()] {
            assert_eq!(
                descriptor
                    .coerce(&ParamValue::Choice(valid.to_owned()))
                    .unwrap(),
                ParamValue::Choice(valid.to_owned()),
                "{valid}"
            );
        }

        let too_long_id = "a".repeat(65);
        for invalid in [
            "",
            "Upper",
            "with space",
            "dot.wav",
            "path/slash",
            "café",
            too_long_id.as_str(),
        ] {
            assert!(
                descriptor
                    .coerce(&ParamValue::Choice(invalid.to_owned()))
                    .is_err(),
                "{invalid}"
            );
        }
        assert!(descriptor.coerce(&ParamValue::Bool(false)).is_err());
    }
}

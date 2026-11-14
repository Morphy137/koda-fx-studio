//! The order of the seven reorderable modules, and the layout of every slot of the voice chain.
//!
//! The chain is `input_gain`, the input tap, the seven reorderable modules, `output_gain`, the
//! mute stage, the loudness tap and the output tap. Only the seven middle modules move; every
//! other slot is fixed (see [`slot_ids`]).

use fs_dsp::chain::ProcessorId;

use crate::error::ServiceError;
use crate::loudness_tap::LOUDNESS_TAP_ID;
use crate::modules::{
    COMPRESSOR, DEESSER, DENOISE, EQ, GATE, INPUT_GAIN, LIMITER, ModuleInfo, OUTPUT_GAIN,
    SATURATION,
};
use crate::mute_stage::MUTE_STAGE_ID;
use crate::visual_tap::{INPUT_TAP_ID, OUTPUT_TAP_ID};

/// Number of modules the user can reorder.
pub const REORDERABLE_COUNT: usize = 7;

/// The reorderable modules in their default order.
pub const REORDERABLE_MODULES: [ModuleInfo; REORDERABLE_COUNT] =
    [DENOISE, GATE, EQ, COMPRESSOR, DEESSER, SATURATION, LIMITER];

/// Chain slot of the first reorderable module: after the input gain and the input tap.
pub(crate) const FIRST_REORDERABLE_SLOT: usize = 2;

/// A permutation of the reorderable modules.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChainOrder {
    modules: [ModuleInfo; REORDERABLE_COUNT],
}

impl Default for ChainOrder {
    fn default() -> Self {
        Self {
            modules: REORDERABLE_MODULES,
        }
    }
}

impl ChainOrder {
    /// Parses `ids`, which must name every reorderable module exactly once.
    pub fn parse<S: AsRef<str>>(ids: &[S]) -> Result<Self, ServiceError> {
        if ids.len() != REORDERABLE_COUNT {
            return Err(ServiceError::InvalidChainOrder(
                "the order must list exactly the seven reorderable modules",
            ));
        }
        let mut modules = REORDERABLE_MODULES;
        for (slot, id) in ids.iter().enumerate() {
            let module = find_module(id.as_ref()).ok_or(ServiceError::InvalidChainOrder(
                "the order names a module that cannot be reordered",
            ))?;
            if modules[..slot].contains(&module) {
                return Err(ServiceError::InvalidChainOrder(
                    "the order lists a module twice",
                ));
            }
            modules[slot] = module;
        }
        Ok(Self { modules })
    }

    /// The order described by `ids`, repaired instead of rejected: unknown and repeated ids are
    /// dropped and missing modules follow in their default order.
    pub fn from_ids_lenient<S: AsRef<str>>(ids: &[S]) -> Self {
        let mut modules = Vec::with_capacity(REORDERABLE_COUNT);
        let wanted = ids
            .iter()
            .filter_map(|id| find_module(id.as_ref()))
            .chain(REORDERABLE_MODULES);
        for module in wanted {
            if !modules.contains(&module) {
                modules.push(module);
            }
        }
        Self {
            modules: std::array::from_fn(|index| modules[index]),
        }
    }

    /// The module ids, first to last.
    pub fn ids(&self) -> Vec<String> {
        self.modules
            .iter()
            .map(|module| module.id.to_owned())
            .collect()
    }

    /// The processor ids of the modules, first to last.
    pub(crate) fn processor_ids(&self) -> impl Iterator<Item = ProcessorId> + '_ {
        self.modules.iter().map(|module| module.processor_id)
    }
}

fn find_module(id: &str) -> Option<ModuleInfo> {
    REORDERABLE_MODULES
        .iter()
        .find(|module| module.id == id)
        .copied()
}

/// Every slot of the voice chain, first to last, for the given order.
pub(crate) fn slot_ids(order: &ChainOrder) -> Vec<ProcessorId> {
    let mut slots = vec![INPUT_GAIN.processor_id, INPUT_TAP_ID];
    slots.extend(order.processor_ids());
    slots.extend([
        OUTPUT_GAIN.processor_id,
        MUTE_STAGE_ID,
        LOUDNESS_TAP_ID,
        OUTPUT_TAP_ID,
    ]);
    slots
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::MODULES;

    fn ids(order: &[&str]) -> Vec<String> {
        order.iter().map(|id| (*id).to_owned()).collect()
    }

    #[test]
    fn the_reorderable_modules_are_the_middle_of_the_chain() {
        assert_eq!(REORDERABLE_MODULES, MODULES[1..MODULES.len() - 1]);
    }

    #[test]
    fn the_default_order_is_the_module_order() {
        let default = ChainOrder::default();
        let expected: Vec<String> = MODULES[1..MODULES.len() - 1]
            .iter()
            .map(|module| module.id.to_owned())
            .collect();
        assert_eq!(default.ids(), expected);
    }

    #[test]
    fn a_permutation_is_accepted() {
        let reversed: Vec<String> = ChainOrder::default().ids().into_iter().rev().collect();
        let parsed = ChainOrder::parse(&reversed).unwrap();
        assert_eq!(parsed.ids(), reversed);
    }

    #[test]
    fn anything_but_a_permutation_is_rejected() {
        let default = ChainOrder::default().ids();
        let mut duplicate = default.clone();
        duplicate[6] = duplicate[0].clone();
        let mut fixed_module = default.clone();
        fixed_module[0] = "input_gain".to_owned();
        let mut unknown = default.clone();
        unknown[3] = "reverb".to_owned();
        let cases = [
            Vec::new(),
            default[..6].to_vec(),
            [default.clone(), ids(&["gate"])].concat(),
            duplicate,
            fixed_module,
            unknown,
            ids(&["output_gain"; 7]),
        ];
        for case in cases {
            let error = ChainOrder::parse(&case).unwrap_err();
            assert_eq!(error.code(), "audio.invalid_chain_order", "{case:?}");
        }
    }

    #[test]
    fn the_lenient_parser_repairs_instead_of_failing() {
        let repaired = ChainOrder::from_ids_lenient(&ids(&["limiter", "bogus", "eq", "eq"]));
        assert_eq!(
            repaired.ids(),
            ids(&[
                "limiter",
                "eq",
                "denoise",
                "gate",
                "compressor",
                "deesser",
                "saturation"
            ])
        );
        let empty: [&str; 0] = [];
        assert_eq!(ChainOrder::from_ids_lenient(&empty), ChainOrder::default());
    }

    #[test]
    fn the_fixed_slots_never_move() {
        let reversed: Vec<String> = ChainOrder::default().ids().into_iter().rev().collect();
        for order in [ChainOrder::default(), ChainOrder::parse(&reversed).unwrap()] {
            let slots = slot_ids(&order);
            assert_eq!(slots.len(), REORDERABLE_COUNT + 6);
            assert_eq!(slots[0], INPUT_GAIN.processor_id);
            assert_eq!(slots[1], INPUT_TAP_ID);
            assert_eq!(
                slots[FIRST_REORDERABLE_SLOT],
                order.processor_ids().next().unwrap()
            );
            let tail = &slots[slots.len() - 4..];
            assert_eq!(
                tail,
                [
                    OUTPUT_GAIN.processor_id,
                    MUTE_STAGE_ID,
                    LOUDNESS_TAP_ID,
                    OUTPUT_TAP_ID
                ]
            );
        }
    }
}

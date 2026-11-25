//! The order of the seven reorderable modules, and the layout of every slot of the voice chain.
//!
//! The chain is `echo_cancel`, `input_gain`, the input tap, the seven reorderable modules,
//! `output_gain`, the mute stage, the loudness tap and the output tap. Only the seven middle modules move; every
//! other slot is fixed (see [`slot_ids`]).

use fs_dsp::chain::ProcessorId;

use crate::error::ServiceError;
use crate::loudness_tap::LOUDNESS_TAP_ID;
use crate::modules::{
    COMPRESSOR, DEESSER, DENOISE, ECHO_CANCEL, EQ, FX_COUNT, FX_MODULES, GATE, INPUT_GAIN, LIMITER,
    ModuleInfo, OUTPUT_GAIN, SATURATION,
};
use crate::mute_stage::MUTE_STAGE_ID;
use crate::visual_tap::{INPUT_TAP_ID, OUTPUT_TAP_ID};

/// Number of modules the user can reorder.
pub const REORDERABLE_COUNT: usize = 7;

/// The reorderable modules in their default order.
pub const REORDERABLE_MODULES: [ModuleInfo; REORDERABLE_COUNT] =
    [DENOISE, GATE, EQ, COMPRESSOR, DEESSER, SATURATION, LIMITER];

/// Chain slot of the first reorderable module: after the echo canceller, the input gain and the
/// input tap.
#[cfg(test)]
pub(crate) const FIRST_REORDERABLE_SLOT: usize = 3;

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
/// Processor ids for every slot in the voice chain, from input to output, with the
/// non-reorderable voice-FX block always placed immediately before [`LIMITER`].
pub(crate) fn slot_ids(order: &ChainOrder) -> Vec<ProcessorId> {
    let mut slots = Vec::with_capacity(REORDERABLE_COUNT + FX_COUNT + 7);
    slots.extend([
        ECHO_CANCEL.processor_id,
        INPUT_GAIN.processor_id,
        INPUT_TAP_ID,
    ]);
    for id in order.processor_ids() {
        if id == LIMITER.processor_id {
            slots.extend(FX_MODULES.iter().map(|module| module.processor_id));
        }
        slots.push(id);
    }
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
    use crate::modules::{FX_MODULES, MODULES, is_fx_module};

    fn ids(order: &[&str]) -> Vec<String> {
        order.iter().map(|id| (*id).to_owned()).collect()
    }

    #[test]
    fn the_reorderable_modules_are_the_middle_of_the_chain() {
        let reorderable: Vec<ModuleInfo> = MODULES
            .iter()
            .copied()
            .filter(|module| module.is_reorderable)
            .collect();
        assert_eq!(REORDERABLE_MODULES.as_slice(), reorderable.as_slice());
        assert!(
            REORDERABLE_MODULES
                .iter()
                .all(|module| !is_fx_module(module.id))
        );
    }

    #[test]
    fn the_default_order_is_the_module_order() {
        let default = ChainOrder::default();
        let expected: Vec<String> = MODULES
            .iter()
            .filter(|module| module.is_reorderable)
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
            assert_eq!(slots.len(), REORDERABLE_COUNT + FX_COUNT + 7);
            assert_eq!(slots[0], ECHO_CANCEL.processor_id);
            assert_eq!(slots[1], INPUT_GAIN.processor_id);
            assert_eq!(slots[2], INPUT_TAP_ID);
            let first_expected = if order.processor_ids().next() == Some(LIMITER.processor_id) {
                FX_MODULES[0].processor_id
            } else {
                order.processor_ids().next().unwrap()
            };
            assert_eq!(slots[FIRST_REORDERABLE_SLOT], first_expected);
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

    #[test]
    fn the_chain_has_room_for_every_slot() {
        let slots = slot_ids(&ChainOrder::default());
        assert!(slots.len() <= fs_dsp::chain::MAX_CHAIN_SLOTS);
    }

    #[test]
    fn fx_block_always_sits_directly_before_limiter_for_every_chain_order() {
        let fx_ids: Vec<ProcessorId> = FX_MODULES
            .iter()
            .map(|module| module.processor_id)
            .collect();
        let others = [
            "denoise",
            "gate",
            "eq",
            "compressor",
            "deesser",
            "saturation",
        ];
        for limiter_pos in 0..=others.len() {
            let mut order_ids: Vec<&str> = others[..limiter_pos].to_vec();
            order_ids.push("limiter");
            order_ids.extend_from_slice(&others[limiter_pos..]);
            let order = ChainOrder::parse(&order_ids).unwrap();
            let slots = slot_ids(&order);
            let limiter_slot = slots
                .iter()
                .position(|id| *id == LIMITER.processor_id)
                .expect("limiter present");
            assert!(limiter_slot >= FIRST_REORDERABLE_SLOT + FX_COUNT);
            assert_eq!(
                &slots[limiter_slot - FX_COUNT..limiter_slot],
                fx_ids.as_slice()
            );
            let ids: Vec<u32> = fx_ids.iter().map(|id| id.0).collect();
            assert_eq!(
                ids,
                [
                    20, 14, 23, 24, 25, 21, 38, 15, 26, 16, 31, 17, 32, 33, 34, 37, 36, 35, 28, 27,
                    18, 30, 19, 29, 22
                ]
            );
        }
    }
}

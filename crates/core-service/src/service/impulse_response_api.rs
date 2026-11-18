//! The convolution reverb's impulse responses on [`AudioService`]: importing, listing, removing
//! and keeping the running chain in step with the selected slot.

use std::path::Path;

use fs_voice_fx::effects::IrKernel;

use super::AudioService;
use crate::error::ServiceError;
use crate::impulse_response::{IR_PARAM_ID, ImpulseResponseInfo, NO_SLOT_ID};
use crate::params::ParamValue;

impl AudioService {
    /// The slots and what they hold. A slot whose kept copy is gone or damaged says so; selecting
    /// it leaves the effect bypassed.
    pub fn impulse_responses(&mut self) -> Vec<ImpulseResponseInfo> {
        self.impulse_responses.list()
    }

    /// Imports the audio file at `source` into `slot` (`slot_1` to `slot_4`), replacing its
    /// content, and reloads the chain when that slot is the selected one. Decodes on the calling
    /// thread, so call it from a worker, not the audio thread.
    pub fn import_impulse_response(
        &mut self,
        slot: &str,
        source: &Path,
    ) -> Result<ImpulseResponseInfo, ServiceError> {
        let info = self.impulse_responses.import(slot, source)?;
        if self.selected_impulse_response() == slot {
            self.sync_impulse_response();
        }
        Ok(info)
    }

    /// Empties `slot`. A preset that still names it keeps the reference and plays as a bypass.
    pub fn remove_impulse_response(&mut self, slot: &str) -> Result<(), ServiceError> {
        self.impulse_responses.remove(slot)?;
        if self.selected_impulse_response() == slot {
            self.sync_impulse_response();
        }
        Ok(())
    }

    /// The slot id chosen in `fx_ir_reverb.ir`, or `none`.
    pub(super) fn selected_impulse_response(&self) -> String {
        self.settings
            .chain
            .get(IR_PARAM_ID)
            .and_then(ParamValue::as_choice)
            .unwrap_or(NO_SLOT_ID)
            .to_owned()
    }

    /// The kernel of the selected slot, or `None` when no slot is selected or the slot cannot be
    /// loaded (missing or damaged file). A failure is not an error of the caller: the effect is
    /// bypassed and [`impulse_responses`](Self::impulse_responses) reports why.
    pub(super) fn selected_impulse_response_kernel(&mut self) -> Option<IrKernel> {
        let slot = self.selected_impulse_response();
        (slot != NO_SLOT_ID)
            .then(|| self.impulse_responses.kernel(&slot).ok())
            .flatten()
    }

    /// Loads the selected slot into the running chain.
    pub(super) fn sync_impulse_response(&mut self) {
        let kernel = self.selected_impulse_response_kernel();
        if let Some(session) = &mut self.session {
            session.handles.set_impulse_response(kernel);
        }
    }
}

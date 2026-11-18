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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::impulse_response::SlotStatus;
    use crate::storage::atomic_file::test_support::TempDir;

    fn wav_bytes(samples: &[f32]) -> Vec<u8> {
        let data_len = (samples.len() * 2) as u32;
        let mut bytes = b"RIFF".to_vec();
        bytes.extend_from_slice(&(36 + data_len).to_le_bytes());
        bytes.extend_from_slice(b"WAVEfmt ");
        for field in [16_u32, 0x0001_0001, 48_000, 96_000, 0x0010_0002] {
            bytes.extend_from_slice(&field.to_le_bytes());
        }
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&data_len.to_le_bytes());
        for sample in samples {
            bytes.extend_from_slice(&((sample * 30_000.0) as i16).to_le_bytes());
        }
        bytes
    }

    #[test]
    fn a_slot_survives_a_restart_and_a_missing_file_only_bypasses_the_effect() {
        let dir = TempDir::new();
        let source = dir.path().join("room.wav");
        let tail: Vec<f32> = (0..12_000)
            .map(|i| (-(i as f32) / 3_000.0).exp() * 0.5)
            .collect();
        std::fs::write(&source, wav_bytes(&tail)).unwrap();

        let (mut service, _) = AudioService::open(dir.path());
        let info = service.import_impulse_response("slot_1", &source).unwrap();
        assert_eq!(info.status, SlotStatus::Ready);
        service
            .set_param(IR_PARAM_ID, ParamValue::Choice("slot_1".to_owned()))
            .unwrap();
        assert_eq!(service.selected_impulse_response(), "slot_1");

        let (mut reopened, _) = AudioService::open(dir.path());
        // The slot choice itself belongs to the active character; the slots belong to the app.
        assert_eq!(reopened.impulse_responses()[0].status, SlotStatus::Ready);
        reopened
            .set_param(IR_PARAM_ID, ParamValue::Choice("slot_1".to_owned()))
            .unwrap();
        assert!(reopened.selected_impulse_response_kernel().is_some());

        reopened.remove_impulse_response("slot_1").unwrap();
        // The reference stays (presets keep working), the effect is a bypass.
        assert_eq!(reopened.selected_impulse_response(), "slot_1");
        assert!(reopened.selected_impulse_response_kernel().is_none());
        assert_eq!(reopened.impulse_responses()[0].status, SlotStatus::Empty);
        assert!(
            reopened
                .set_param(IR_PARAM_ID, ParamValue::Choice("slot_9".to_owned()))
                .is_err()
        );
    }
}

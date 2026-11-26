//! The convolution reverb's impulse responses on [`AudioService`]: listing, adding, replacing,
//! removing, and keeping the running chain in step with the selected impulse response id.

use fs_voice_fx::effects::IrKernel;

use super::AudioService;
use crate::error::ServiceError;
use crate::impulse_response::{
    IR_PARAM_ID, ImpulseResponseImporter, ImpulseResponseInfo, NO_IR_ID, PreparedImpulseResponse,
};
use crate::params::ParamValue;

impl AudioService {
    /// All imported impulse responses in insertion order. Entries whose kept copy is gone or
    /// damaged report so; selecting them leaves the effect bypassed.
    pub fn impulse_responses(&mut self) -> Vec<ImpulseResponseInfo> {
        self.impulse_responses.list()
    }

    /// The slow half of an import (decode, check and copy a file). Take it under the service
    /// lock, run [`ImpulseResponseImporter::prepare`] without it, then register the result with
    /// [`add_impulse_response`](Self::add_impulse_response) or
    /// [`replace_impulse_response`](Self::replace_impulse_response).
    pub fn impulse_response_importer(&self) -> ImpulseResponseImporter {
        self.impulse_responses.importer()
    }

    /// Adds a prepared file to the library as a new impulse response.
    pub fn add_impulse_response(
        &mut self,
        prepared: PreparedImpulseResponse,
    ) -> Result<ImpulseResponseInfo, ServiceError> {
        let info = self.impulse_responses.register(prepared)?;
        if self.selected_impulse_response() == info.id {
            self.sync_impulse_response();
        }
        Ok(info)
    }

    /// Replaces impulse response `id` in place with a prepared file, and reloads the chain when
    /// `id` is currently selected.
    pub fn replace_impulse_response(
        &mut self,
        id: &str,
        prepared: PreparedImpulseResponse,
    ) -> Result<ImpulseResponseInfo, ServiceError> {
        let info = self.impulse_responses.register_replacement(id, prepared)?;
        if self.selected_impulse_response() == id {
            self.sync_impulse_response();
        }
        Ok(info)
    }

    /// Removes impulse response `id` and deletes its kept copy. When `id` was selected in
    /// `fx_ir_reverb.ir`, resets the parameter to `"none"`, clears the live kernel, marks settings
    /// dirty, and returns `Ok(true)`; otherwise returns `Ok(false)`.
    pub fn remove_impulse_response(&mut self, id: &str) -> Result<bool, ServiceError> {
        self.impulse_responses.remove(id)?;
        if self.selected_impulse_response() == id {
            self.settings.chain.insert(
                IR_PARAM_ID.to_owned(),
                ParamValue::Choice(NO_IR_ID.to_owned()),
            );
            self.sync_impulse_response();
            self.touch();
            return Ok(true);
        }
        Ok(false)
    }

    /// The impulse response id chosen in `fx_ir_reverb.ir`, or `none`.
    pub(super) fn selected_impulse_response(&self) -> String {
        self.settings
            .chain
            .get(IR_PARAM_ID)
            .and_then(ParamValue::as_choice)
            .unwrap_or(NO_IR_ID)
            .to_owned()
    }

    /// The kernel of the selected impulse response, or `None` when none is selected or the entry
    /// cannot be loaded (missing or damaged file). A failure is not an error of the caller: the
    /// effect is bypassed and [`impulse_responses`](Self::impulse_responses) reports why.
    pub(super) fn selected_impulse_response_kernel(&mut self) -> Option<IrKernel> {
        let id = self.selected_impulse_response();
        (id != NO_IR_ID)
            .then(|| self.impulse_responses.kernel(&id).ok())
            .flatten()
    }

    /// Loads the selected impulse response into the running chain.
    pub(super) fn sync_impulse_response(&mut self) {
        let kernel = self.selected_impulse_response_kernel();
        if let Some(session) = &mut self.session {
            session.handles.set_impulse_response(kernel);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::impulse_response::ImpulseResponseStatus;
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

    fn write_ir_wav(dir: &Path, name: &str, len: usize) -> std::path::PathBuf {
        let path = dir.join(name);
        let tail: Vec<f32> = (0..len)
            .map(|i| (-(i as f32) / 3_000.0).exp() * 0.5)
            .collect();
        std::fs::write(&path, wav_bytes(&tail)).unwrap();
        path
    }

    #[test]
    fn library_supports_more_than_four_items_replace_remove_and_restart() {
        let dir = TempDir::new();
        let sources = [
            write_ir_wav(dir.path(), "Room.wav", 12_000),
            write_ir_wav(dir.path(), "Hall.wav", 12_000),
            write_ir_wav(dir.path(), "Plate.wav", 12_000),
            write_ir_wav(dir.path(), "Spring.wav", 12_000),
            write_ir_wav(dir.path(), "Cathedral.wav", 12_000),
        ];

        let (mut service, _) = AudioService::open(dir.path());
        let mut added = Vec::new();
        for source in &sources {
            let prepared = service.impulse_response_importer().prepare(source).unwrap();
            let info = service.add_impulse_response(prepared).unwrap();
            assert_eq!(info.status, ImpulseResponseStatus::Ready);
            added.push(info);
        }
        assert_eq!(service.impulse_responses().len(), 5);

        let selected_id = added[1].id.clone();
        service
            .set_param(IR_PARAM_ID, ParamValue::Choice(selected_id.clone()))
            .unwrap();
        assert_eq!(service.selected_impulse_response(), selected_id);
        // Save into a user character so the selection itself survives a restart.
        service.save_character("Hall Space").unwrap();
        service.flush().unwrap();

        // Replace in place preserves id, order, and selection.
        let replacement = write_ir_wav(dir.path(), "Longer Hall.wav", 36_000);
        let prepared = service
            .impulse_response_importer()
            .prepare(&replacement)
            .unwrap();
        let replaced = service
            .replace_impulse_response(&selected_id, prepared)
            .unwrap();
        assert_eq!(replaced.id, selected_id);
        assert_eq!(replaced.name, "Longer Hall");
        assert_eq!(service.impulse_responses()[1].id, selected_id);
        assert_eq!(service.selected_impulse_response(), selected_id);

        let (mut reopened, _) = AudioService::open(dir.path());
        let reopened_list = reopened.impulse_responses();
        assert_eq!(reopened_list.len(), 5);
        assert_eq!(reopened_list[1].id, selected_id);
        assert_eq!(reopened_list[1].name, "Longer Hall");
        assert_eq!(reopened_list[1].status, ImpulseResponseStatus::Ready);
        assert_eq!(reopened.selected_impulse_response(), selected_id);
        assert!(reopened.selected_impulse_response_kernel().is_some());

        // Removing an unselected item keeps the active selection and returns false.
        assert!(!reopened.remove_impulse_response(&added[0].id).unwrap());
        assert_eq!(reopened.selected_impulse_response(), selected_id);

        // Removing the selected item resets fx_ir_reverb.ir to "none" and returns true.
        assert!(reopened.remove_impulse_response(&selected_id).unwrap());
        assert_eq!(reopened.selected_impulse_response(), NO_IR_ID);
        assert!(reopened.selected_impulse_response_kernel().is_none());
        // Save the character update so restarting keeps fx_ir_reverb.ir = "none".
        reopened.save_active_character().unwrap();
        reopened.flush().unwrap();

        let (mut reopened_again, _) = AudioService::open(dir.path());
        assert_eq!(reopened_again.selected_impulse_response(), NO_IR_ID);

        // Missing and unreadable files on disk report their status and bypass the effect.
        let missing_id = added[2].id.clone();
        let corrupt_id = added[3].id.clone();
        let ir_dir = dir.path().join(crate::impulse_response::IR_DIR_NAME);
        std::fs::remove_file(ir_dir.join(format!("{missing_id}.wav"))).unwrap();
        std::fs::write(ir_dir.join(format!("{corrupt_id}.wav")), b"corrupt data").unwrap();

        let (mut with_broken, _) = AudioService::open(dir.path());
        let list = with_broken.impulse_responses();
        let missing_entry = list.iter().find(|item| item.id == missing_id).unwrap();
        let corrupt_entry = list.iter().find(|item| item.id == corrupt_id).unwrap();
        assert_eq!(missing_entry.status, ImpulseResponseStatus::Missing);
        assert_eq!(missing_entry.duration_s, None);
        assert_eq!(corrupt_entry.status, ImpulseResponseStatus::Unreadable);
        assert_eq!(corrupt_entry.duration_s, None);

        with_broken
            .set_param(IR_PARAM_ID, ParamValue::Choice(missing_id))
            .unwrap();
        assert!(with_broken.selected_impulse_response_kernel().is_none());

        // Invalid choice ids are still rejected.
        assert!(
            reopened_again
                .set_param(IR_PARAM_ID, ParamValue::Choice("../bad".to_owned()))
                .is_err()
        );
    }
}

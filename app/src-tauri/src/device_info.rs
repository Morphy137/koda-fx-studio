//! Read-only device information command for the Device screen.

use fs_core_service::mic_info::{self, MicDeviceInfo};

/// What Windows reports about a capture endpoint (the active microphone).
#[tauri::command(async)]
pub fn device_mic_info(endpoint_id: String) -> Result<MicDeviceInfo, String> {
    mic_info::read_mic_info(&endpoint_id)
}

//! Read-only information about the active microphone, for the Device screen.

pub use fs_routing::mic_info::{Connection, MicDeviceInfo};

/// Describes the capture endpoint `endpoint_id`. Fields Windows does not report are `None`.
pub fn read_mic_info(endpoint_id: &str) -> Result<MicDeviceInfo, String> {
    #[cfg(windows)]
    {
        fs_routing::read_mic_info(endpoint_id)
    }
    #[cfg(not(windows))]
    {
        let _ = endpoint_id;
        Err("device information needs Windows".to_owned())
    }
}

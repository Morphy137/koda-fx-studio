//! Opens the exclusive-mode render client of a virtual cable (before the real-time loop starts).
//!
//! Every entry point demands an [`ExclusiveRenderPermit`], so exclusive streams cannot be
//! created for the microphone, for headphones or for any non-cable device.

use windows::Win32::Media::Audio::{AUDCLNT_E_BUFFER_SIZE_NOT_ALIGNED, IAudioClient, IMMDevice};

use crate::error::{Context, ProbeError, Result};
use crate::exclusive::{
    ExclusiveRenderPermit, ExclusiveReport, FormatSupport, aligned_buffer_duration_hns,
    first_accepted, format_probe_lines, probe_candidates,
};
use crate::wasapi::{
    activate, buffer_size_frames, device_periods, initialize_exclusive_render,
    is_exclusive_format_supported,
};

/// Asks the device which candidate exclusive formats it accepts at `sample_rate` / `channels`.
pub fn probe_formats(
    client: &IAudioClient,
    permit: &ExclusiveRenderPermit,
    sample_rate: u32,
    channels: u16,
) -> Result<Vec<FormatSupport>> {
    probe_candidates(|format| {
        is_exclusive_format_supported(client, permit, &format.waveformat(sample_rate, channels))
    })
}

/// Initialises an event-driven exclusive render client with the device's minimum period and the
/// first accepted sample format. The buffer is re-aligned and the client re-created once when the
/// driver reports `AUDCLNT_E_BUFFER_SIZE_NOT_ALIGNED`.
pub fn open_exclusive_render(
    device: &IMMDevice,
    permit: &ExclusiveRenderPermit,
    sample_rate: u32,
    channels: u16,
) -> Result<(IAudioClient, ExclusiveReport)> {
    let client: IAudioClient = activate(device)?;
    let periods = device_periods(&client)?;
    let probes = probe_formats(&client, permit, sample_rate, channels)?;
    let sample_format = first_accepted(&probes).ok_or_else(|| {
        ProbeError::new(format!(
            "the device accepted none of the candidate exclusive formats:\n{}",
            format_probe_lines(&probes, sample_rate, channels).join("\n")
        ))
    })?;
    let wave = sample_format.waveformat(sample_rate, channels);
    let requested = periods.minimum_hns;
    let report = |client, realigned, requested_duration_hns| {
        (
            client,
            ExclusiveReport {
                sample_format,
                probes: probes.clone(),
                device_default_period_hns: periods.default_hns,
                device_minimum_period_hns: periods.minimum_hns,
                requested_duration_hns,
                realigned,
            },
        )
    };

    match initialize_exclusive_render(&client, permit, requested, &wave) {
        Ok(()) => Ok(report(client, false, requested)),
        Err(error) if error.code() == AUDCLNT_E_BUFFER_SIZE_NOT_ALIGNED => {
            // The failed client still knows the aligned size, but it cannot be re-initialised:
            // a fresh client is required for the retry.
            let aligned_frames = buffer_size_frames(&client)?;
            let aligned = aligned_buffer_duration_hns(aligned_frames, sample_rate);
            let retry_client: IAudioClient = activate(device)?;
            initialize_exclusive_render(&retry_client, permit, aligned, &wave)
                .context(&open_failure_message("after re-aligning the buffer"))?;
            Ok(report(retry_client, true, aligned))
        }
        Err(error) => Err(ProbeError::from(error))
            .context(&open_failure_message("with the minimum device period")),
    }
}

fn open_failure_message(detail: &str) -> String {
    format!(
        "open exclusive render stream {detail} (the device may be in use by another client, or \
         exclusive mode may be disabled for it in Windows Sound settings)"
    )
}

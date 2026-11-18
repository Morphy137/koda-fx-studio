//! Opening the three streams (setup phase, before the real-time loops run).
//!
//! Everything here may allocate and format errors; none of it runs inside an audio callback.

use windows::Win32::Media::Audio::{
    AUDCLNT_E_BUFFER_SIZE_NOT_ALIGNED, AUDCLNT_E_UNSUPPORTED_FORMAT,
    AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
    IAudioCaptureClient, IAudioRenderClient, IMMDeviceEnumerator,
};

use crate::devices::{DeviceInfo, DeviceKind};
use crate::drift::shared_target_padding_frames;
use crate::error::{EngineError, Result, Step, hresult_bits};
use crate::format::{
    ENGINE_SAMPLE_RATE, EXCLUSIVE_CANDIDATES, SharedStreamPlan, exclusive_waveformat,
    frames_to_hns, hns_to_frames, plan_shared_stream, shared_waveformat,
};
use crate::status::{SampleFormat, StreamInfo, StreamMode, StreamRole};
use crate::sys::{AudioClient, EventHandle, open_endpoint};

/// Channel count of the cable in exclusive mode.
const EXCLUSIVE_CHANNELS: u16 = 2;
/// Generic failure code, used when a fallback has no HRESULT of its own (E_FAIL).
const E_FAIL_BITS: u32 = 0x8000_4005;

/// An initialised, not yet started capture stream.
pub struct OpenedCapture {
    pub client: AudioClient,
    pub event: EventHandle,
    pub service: IAudioCaptureClient,
    pub info: StreamInfo,
}

/// An initialised, not yet started render stream (cable or monitor).
pub struct OpenedRender {
    pub client: AudioClient,
    pub event: EventHandle,
    pub service: IAudioRenderClient,
    pub info: StreamInfo,
    /// Frames of padding a shared stream keeps queued.
    pub target_padding_frames: u32,
    /// Set when exclusive mode was wanted but failed: the HRESULT of the exclusive failure.
    pub fallback_hresult: Option<u32>,
}

impl OpenedRender {
    pub fn is_exclusive(&self) -> bool {
        self.info.mode == StreamMode::Exclusive
    }
}

/// The parts of a shared-mode stream common to capture and render.
struct SharedParts {
    client: AudioClient,
    event: EventHandle,
    plan: SharedStreamPlan,
    period_frames: u32,
    buffer_frames: u32,
}

fn conversion_flags(plan: &SharedStreamPlan) -> u32 {
    if plan.needs_conversion {
        AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY
    } else {
        0
    }
}

fn open_shared_parts(
    enumerator: &IMMDeviceEnumerator,
    endpoint: &DeviceInfo,
) -> Result<SharedParts> {
    let device = open_endpoint(enumerator, &endpoint.id)?;
    let client = AudioClient::activate(&device)?;
    let plan = plan_shared_stream(&client.mix_format()?);
    let periods = client.device_periods()?;
    client.initialize_shared(
        conversion_flags(&plan),
        periods.default_hns,
        &shared_waveformat(&plan),
    )?;
    let event = EventHandle::create()?;
    client.set_event_handle(&event)?;
    let period_frames = client
        .current_engine_period_frames()
        .unwrap_or_else(|| hns_to_frames(periods.default_hns, plan.sample_rate));
    let buffer_frames = client.buffer_size_frames()?;
    Ok(SharedParts {
        client,
        event,
        plan,
        period_frames,
        buffer_frames,
    })
}

fn stream_info(
    role: StreamRole,
    endpoint: &DeviceInfo,
    mode: StreamMode,
    sample_format: SampleFormat,
    channels: u16,
    period_frames: u32,
    buffer_frames: u32,
) -> StreamInfo {
    StreamInfo {
        role,
        device_id: endpoint.id.clone(),
        device_name: endpoint.name.clone(),
        mode,
        sample_rate: ENGINE_SAMPLE_RATE,
        channels,
        sample_format,
        period_frames,
        buffer_frames,
    }
}

/// Opens the capture endpoint in shared mode, event driven.
pub fn open_capture(
    enumerator: &IMMDeviceEnumerator,
    endpoint: &DeviceInfo,
) -> Result<OpenedCapture> {
    let parts = open_shared_parts(enumerator, endpoint)?;
    let service = parts.client.capture_service()?;
    let info = stream_info(
        StreamRole::Capture,
        endpoint,
        StreamMode::Shared,
        SampleFormat::Float32,
        parts.plan.channels,
        parts.period_frames,
        parts.buffer_frames,
    );
    Ok(OpenedCapture {
        client: parts.client,
        event: parts.event,
        service,
        info,
    })
}

fn open_shared_render(
    enumerator: &IMMDeviceEnumerator,
    endpoint: &DeviceInfo,
    role: StreamRole,
    mode: StreamMode,
) -> Result<OpenedRender> {
    let parts = open_shared_parts(enumerator, endpoint)?;
    let service = parts.client.render_service()?;
    let info = stream_info(
        role,
        endpoint,
        mode,
        SampleFormat::Float32,
        parts.plan.channels,
        parts.period_frames,
        parts.buffer_frames,
    );
    Ok(OpenedRender {
        client: parts.client,
        event: parts.event,
        service,
        target_padding_frames: shared_target_padding_frames(
            parts.period_frames,
            parts.buffer_frames,
        ),
        info,
        fallback_hresult: None,
    })
}

/// Opens the monitor endpoint in shared mode (never exclusive).
pub fn open_monitor(
    enumerator: &IMMDeviceEnumerator,
    endpoint: &DeviceInfo,
) -> Result<OpenedRender> {
    open_shared_render(
        enumerator,
        endpoint,
        StreamRole::Monitor,
        StreamMode::Shared,
    )
}

/// First candidate format the device accepts in exclusive mode, with every verdict for errors.
fn pick_exclusive_format(client: &AudioClient) -> Result<SampleFormat> {
    let mut verdicts = Vec::new();
    for format in EXCLUSIVE_CANDIDATES {
        let wave = exclusive_waveformat(format, ENGINE_SAMPLE_RATE, EXCLUSIVE_CHANNELS);
        if client.is_exclusive_format_supported(&wave)? {
            return Ok(format);
        }
        verdicts.push(format!("{format:?} rejected"));
    }
    Err(EngineError::NoExclusiveFormat {
        role: StreamRole::Cable,
        details: verdicts.join(", "),
    })
}

/// Opens `endpoint` in exclusive mode, event driven, with the device's minimum period.
fn open_exclusive_cable(
    enumerator: &IMMDeviceEnumerator,
    endpoint: &DeviceInfo,
) -> Result<OpenedRender> {
    let device = open_endpoint(enumerator, &endpoint.id)?;
    let client = AudioClient::activate(&device)?;
    let periods = client.device_periods()?;
    let format = pick_exclusive_format(&client)?;
    let wave = exclusive_waveformat(format, ENGINE_SAMPLE_RATE, EXCLUSIVE_CHANNELS);

    let client = match client.initialize_exclusive(periods.minimum_hns, &wave) {
        Ok(()) => client,
        Err(error) if error.code() == AUDCLNT_E_BUFFER_SIZE_NOT_ALIGNED => {
            // The failed client knows the aligned size but cannot be re-initialised: use a new one.
            let aligned_frames = client.buffer_size_frames()?;
            let retry = AudioClient::activate(&device)?;
            retry
                .initialize_exclusive(
                    frames_to_hns(u64::from(aligned_frames), ENGINE_SAMPLE_RATE),
                    &wave,
                )
                .step("IAudioClient::Initialize (exclusive, re-aligned buffer)")?;
            retry
        }
        Err(error) => {
            return Err(EngineError::from_windows(
                "IAudioClient::Initialize (exclusive)",
                &error,
            ));
        }
    };
    let event = EventHandle::create()?;
    client.set_event_handle(&event)?;
    let buffer_frames = client.buffer_size_frames()?;
    let service = client.render_service()?;
    Ok(OpenedRender {
        client,
        event,
        service,
        info: stream_info(
            StreamRole::Cable,
            endpoint,
            StreamMode::Exclusive,
            format,
            EXCLUSIVE_CHANNELS,
            // In exclusive event mode the period is the whole buffer.
            buffer_frames,
            buffer_frames,
        ),
        target_padding_frames: buffer_frames,
        fallback_hresult: None,
    })
}

/// The HRESULT recorded for an exclusive-mode failure that led to the shared fallback.
pub fn fallback_code(error: &EngineError) -> u32 {
    match error {
        EngineError::NoExclusiveFormat { .. } => {
            hresult_bits(&windows::core::Error::from(AUDCLNT_E_UNSUPPORTED_FORMAT))
        }
        other => other.hresult().unwrap_or(E_FAIL_BITS),
    }
}

/// Whether the cable endpoint may be opened exclusively. Exclusive mode takes a device away from
/// the Windows audio engine, so it is only attempted on a recognised virtual cable.
pub fn may_open_exclusive(endpoint: &DeviceInfo) -> bool {
    endpoint.kind == DeviceKind::VirtualCable
}

/// Whether the cable can be opened exclusively right now. The probe stream is opened and
/// released immediately, never started: it is used to decide whether restarting a cable that
/// runs in the shared fallback is worth interrupting it. Nothing is changed when it fails.
pub fn probe_exclusive_cable(enumerator: &IMMDeviceEnumerator, endpoint: &DeviceInfo) -> bool {
    may_open_exclusive(endpoint) && open_exclusive_cable(enumerator, endpoint).is_ok()
}

/// Opens the cable: exclusive when possible, otherwise shared with the failure recorded.
pub fn open_cable(enumerator: &IMMDeviceEnumerator, endpoint: &DeviceInfo) -> Result<OpenedRender> {
    if !may_open_exclusive(endpoint) {
        return open_shared_render(enumerator, endpoint, StreamRole::Cable, StreamMode::Shared);
    }
    match open_exclusive_cable(enumerator, endpoint) {
        Ok(opened) => Ok(opened),
        Err(exclusive_error) => {
            let code = fallback_code(&exclusive_error);
            let mut shared = open_shared_render(
                enumerator,
                endpoint,
                StreamRole::Cable,
                StreamMode::SharedFallback,
            )
            .map_err(|shared_error| {
                shared_error.with_context(&format!(
                    "shared fallback after exclusive failure ({exclusive_error})"
                ))
            })?;
            shared.fallback_hresult = Some(code);
            Ok(shared)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::devices::{DeviceFlow, classify};

    fn endpoint(name: &str) -> DeviceInfo {
        DeviceInfo {
            id: "id".to_owned(),
            name: name.to_owned(),
            flow: DeviceFlow::Render,
            is_default: false,
            kind: classify(DeviceFlow::Render, name),
            profile: None,
            output_risk: None,
            usb_key: None,
        }
    }

    #[test]
    fn exclusive_is_only_attempted_on_a_recognised_cable() {
        assert!(may_open_exclusive(&endpoint(
            "CABLE Input (VB-Audio Virtual Cable)"
        )));
        assert!(!may_open_exclusive(&endpoint("Audifonos PRO")));
        assert!(!may_open_exclusive(&endpoint(
            "CABLE In 16ch (VB-Audio Virtual Cable)"
        )));
    }

    #[test]
    fn fallback_code_keeps_the_exclusive_hresult() {
        let in_use =
            windows::core::Error::from(windows::Win32::Media::Audio::AUDCLNT_E_DEVICE_IN_USE);
        let error = EngineError::from_windows("IAudioClient::Initialize (exclusive)", &in_use);
        assert_eq!(fallback_code(&error), 0x8889_000A);
    }

    #[test]
    fn rejected_formats_map_to_unsupported_format() {
        let error = EngineError::NoExclusiveFormat {
            role: StreamRole::Cable,
            details: String::new(),
        };
        assert_eq!(fallback_code(&error), 0x8889_0008);
    }

    #[test]
    fn errors_without_an_hresult_fall_back_to_e_fail() {
        assert_eq!(fallback_code(&EngineError::NoCableDevice), E_FAIL_BITS);
    }
}

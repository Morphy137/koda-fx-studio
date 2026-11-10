//! Stream setup common to the capture and render threads: shared mode for everything, plus the
//! opt-in exclusive render stream of a virtual cable.
//!
//! Everything here runs before the real-time loop starts, so allocation and errors with
//! formatted messages are fine.

use std::sync::mpsc::Sender;

use windows::Win32::Media::Audio::{
    AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
    AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, IAudioClient,
};

use crate::error::{Context, ProbeError, Result};
use crate::exclusive::{ExclusiveRenderPermit, ExclusiveReport};
use crate::exclusive_stream::open_exclusive_render;
use crate::flow::Flow;
use crate::format::StreamFormat;
use crate::units::hns_to_frames;
use crate::wasapi::{
    ComGuard, Endpoint, EventHandle, MmcssRegistration, activate, buffer_size_frames,
    create_enumerator, current_engine_period_frames, device_periods, initialize_shared,
    initialize_shared_low_latency, open_endpoint, set_event_handle, stream_latency_hns,
};

/// Generic failure code recorded when a wait on the buffer event fails (E_FAIL).
pub const E_FAIL_CODE: u32 = 0x8000_4005;

/// What one audio thread needs to open its stream.
#[derive(Debug, Clone)]
pub struct StreamPlan {
    pub endpoint: Endpoint,
    pub format: StreamFormat,
    pub needs_conversion: bool,
    pub low_latency: bool,
    /// Present only for a virtual-cable render stream opened in exclusive mode. `format` then
    /// describes the internal f32 frames and the device format is chosen when opening.
    pub exclusive: Option<ExclusiveRenderPermit>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PeriodSource {
    /// `IAudioClient3::GetCurrentSharedModeEnginePeriod` after initialisation.
    EngineCurrent,
    /// Minimum period requested through `InitializeSharedAudioStream`.
    RequestedMinimum,
    /// Default device period from `GetDevicePeriod` (fallback).
    DeviceDefault,
    /// Exclusive event mode: the period is the whole buffer.
    ExclusiveBuffer,
}

impl PeriodSource {
    pub fn label(self) -> &'static str {
        match self {
            PeriodSource::EngineCurrent => "engine period in use",
            PeriodSource::RequestedMinimum => "requested minimum engine period",
            PeriodSource::DeviceDefault => "default device period (fallback)",
            PeriodSource::ExclusiveBuffer => "exclusive event mode: period = buffer",
        }
    }
}

/// Negotiated parameters of an opened stream, sent to the main thread for reporting.
#[derive(Debug, Clone)]
pub struct StreamReport {
    pub flow: Flow,
    pub device_name: String,
    pub format: StreamFormat,
    pub needs_conversion: bool,
    pub low_latency: bool,
    pub buffer_frames: u32,
    pub period_frames: u32,
    pub period_source: PeriodSource,
    pub stream_latency_hns: i64,
    pub mmcss_registered: bool,
    /// How the exclusive render stream was opened; `None` for shared-mode streams.
    pub exclusive: Option<ExclusiveReport>,
}

pub type ReportSender = Sender<std::result::Result<StreamReport, ProbeError>>;

/// An initialised, not yet started, event-driven shared-mode client.
pub struct OpenedStream {
    pub client: IAudioClient,
    pub event: EventHandle,
    pub report: StreamReport,
}

/// Per-thread resources. Field order matters: they are dropped top to bottom, so the audio
/// client is released before the MMCSS registration and COM is uninitialised last.
pub struct ThreadContext {
    pub opened: OpenedStream,
    _mmcss: Option<MmcssRegistration>,
    _com: ComGuard,
}

/// Initialises COM and MMCSS on the current thread and opens the planned stream.
pub fn prepare_thread(plan: &StreamPlan) -> Result<ThreadContext> {
    let com = ComGuard::init_mta()?;
    let mmcss = MmcssRegistration::register_pro_audio().ok();
    let enumerator = create_enumerator()?;
    let mut opened = open_stream(&enumerator, plan)?;
    opened.report.mmcss_registered = mmcss.is_some();
    Ok(ThreadContext {
        opened,
        _mmcss: mmcss,
        _com: com,
    })
}

fn stream_flags(needs_conversion: bool) -> u32 {
    let conversion = if needs_conversion {
        AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY
    } else {
        0
    };
    AUDCLNT_STREAMFLAGS_EVENTCALLBACK | conversion
}

fn open_stream(
    enumerator: &windows::Win32::Media::Audio::IMMDeviceEnumerator,
    plan: &StreamPlan,
) -> Result<OpenedStream> {
    if let Some(permit) = &plan.exclusive {
        return open_exclusive_stream(enumerator, plan, permit);
    }
    let flow = plan.endpoint.flow;
    let device = open_endpoint(enumerator, &plan.endpoint.id)?;
    let client: IAudioClient = activate(&device)?;
    let device_period = device_periods(&client)?;
    let format = plan.format.to_waveformat_extensible();
    let flags = stream_flags(plan.needs_conversion);

    let requested_minimum = if plan.low_latency {
        let period = initialize_shared_low_latency(&client, flags, &format)
            .context(&low_latency_failure_message(plan))?;
        Some(period)
    } else {
        initialize_shared(&client, flags, device_period.default_hns, &format)
            .context(&format!("open {} stream", flow.label()))?;
        None
    };

    let event = EventHandle::create()?;
    set_event_handle(&client, &event)?;

    let (period_frames, period_source) =
        match (current_engine_period_frames(&client), requested_minimum) {
            (Some(frames), _) => (frames, PeriodSource::EngineCurrent),
            (None, Some(frames)) => (frames, PeriodSource::RequestedMinimum),
            (None, None) => (
                hns_to_frames(device_period.default_hns, plan.format.sample_rate),
                PeriodSource::DeviceDefault,
            ),
        };

    let report = StreamReport {
        flow,
        device_name: plan.endpoint.name.clone(),
        format: plan.format,
        needs_conversion: plan.needs_conversion,
        low_latency: plan.low_latency,
        buffer_frames: buffer_size_frames(&client)?,
        period_frames,
        period_source,
        stream_latency_hns: stream_latency_hns(&client)?,
        mmcss_registered: false,
        exclusive: None,
    };
    Ok(OpenedStream {
        client,
        event,
        report,
    })
}

/// Opens the virtual-cable render stream in exclusive mode at the internal rate and channel count.
fn open_exclusive_stream(
    enumerator: &windows::Win32::Media::Audio::IMMDeviceEnumerator,
    plan: &StreamPlan,
    permit: &ExclusiveRenderPermit,
) -> Result<OpenedStream> {
    if !permit.authorises(&plan.endpoint) {
        return Err(ProbeError::new(format!(
            "exclusive mode was not authorised for \"{}\"",
            plan.endpoint.name
        )));
    }
    let device = open_endpoint(enumerator, &plan.endpoint.id)?;
    let (client, exclusive) = open_exclusive_render(
        &device,
        permit,
        plan.format.sample_rate,
        plan.format.channels,
    )?;
    let event = EventHandle::create()?;
    set_event_handle(&client, &event)?;

    let buffer_frames = buffer_size_frames(&client)?;
    let report = StreamReport {
        flow: plan.endpoint.flow,
        device_name: plan.endpoint.name.clone(),
        format: plan.format,
        needs_conversion: false,
        low_latency: false,
        buffer_frames,
        period_frames: buffer_frames,
        period_source: PeriodSource::ExclusiveBuffer,
        stream_latency_hns: stream_latency_hns(&client)?,
        mmcss_registered: false,
        exclusive: Some(exclusive),
    };
    Ok(OpenedStream {
        client,
        event,
        report,
    })
}

fn low_latency_failure_message(plan: &StreamPlan) -> String {
    let base = format!(
        "open {} stream in low-latency mode",
        plan.endpoint.flow.label()
    );
    if plan.needs_conversion {
        format!(
            "{base} (the stream needs sample-rate or format conversion, which IAudioClient3 may \
             refuse; set both devices to the same rate in Windows Sound settings)"
        )
    } else {
        base
    }
}

/// HRESULT bits of a COM error, as recorded in the shared statistics.
pub fn hresult_bits(error: &windows::core::Error) -> u32 {
    // Reinterprets the signed HRESULT as its conventional unsigned representation.
    error.code().0 as u32
}

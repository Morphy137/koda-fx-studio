//! Endpoint selection and stream planning shared by every command that opens streams.

use windows::Win32::Media::Audio::IMMDeviceEnumerator;

use crate::error::{ProbeError, Result};
use crate::exclusive::ExclusiveRenderPermit;
use crate::flow::Flow;
use crate::format::{StreamFormat, default_channel_mask, plan_stream_format};
use crate::matching::select_unique;
use crate::stream::StreamPlan;
use crate::wasapi::{Endpoint, MixFormat, activate, list_endpoints, open_endpoint};

/// Resolves a case-insensitive name substring to exactly one active endpoint.
pub fn select_endpoint(
    enumerator: &IMMDeviceEnumerator,
    flow: Flow,
    needle: &str,
) -> Result<Endpoint> {
    let endpoints = list_endpoints(enumerator, flow)?;
    let names: Vec<String> = endpoints
        .iter()
        .map(|endpoint| endpoint.name.clone())
        .collect();
    let index = select_unique(&names, needle)
        .map_err(|error| ProbeError::new(format!("{} device: {error}", flow.label())))?;
    Ok(endpoints[index].clone())
}

/// The Windows shared-mode mix format of an endpoint.
pub fn query_mix_format(
    enumerator: &IMMDeviceEnumerator,
    endpoint: &Endpoint,
) -> Result<StreamFormat> {
    let device = open_endpoint(enumerator, &endpoint.id)?;
    let client = activate(&device)?;
    Ok(MixFormat::query(&client)?.describe())
}

/// Plans an f32 stream at `internal_rate` that keeps the device channel count.
pub fn build_plan(
    endpoint: Endpoint,
    mix: &StreamFormat,
    internal_rate: u32,
    low_latency: bool,
) -> StreamPlan {
    let planned = plan_stream_format(mix, internal_rate);
    StreamPlan {
        endpoint,
        format: planned.format,
        needs_conversion: planned.needs_conversion,
        low_latency,
        exclusive: None,
    }
}

/// Grants exclusive mode for the render endpoint when it was requested. Fails, before any stream
/// is opened, unless the endpoint is a virtual-cable render device.
pub fn exclusive_permit_if_requested(
    endpoint: &Endpoint,
    requested: bool,
) -> Result<Option<ExclusiveRenderPermit>> {
    if !requested {
        return Ok(None);
    }
    ExclusiveRenderPermit::for_endpoint(endpoint).map(Some)
}

/// Plans the render stream: shared like every other stream, or, with a permit, the exclusive
/// stream of a virtual cable. Exclusive mode has no engine conversion, so the stream keeps the
/// cable's channel count at the internal rate and the device format is chosen when opening.
pub fn build_render_plan(
    endpoint: Endpoint,
    mix: &StreamFormat,
    internal_rate: u32,
    low_latency: bool,
    exclusive: Option<ExclusiveRenderPermit>,
) -> StreamPlan {
    let Some(permit) = exclusive else {
        return build_plan(endpoint, mix, internal_rate, low_latency);
    };
    StreamPlan {
        endpoint,
        format: StreamFormat::f32(
            internal_rate,
            mix.channels,
            default_channel_mask(mix.channels),
        ),
        needs_conversion: false,
        low_latency: false,
        exclusive: Some(permit),
    }
}

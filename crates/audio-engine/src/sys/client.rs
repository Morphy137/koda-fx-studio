//! `IAudioClient` wrapper: format negotiation, initialisation and stream control.

use std::ffi::c_void;
use std::ptr;

use windows::Win32::Foundation::S_FALSE;
use windows::Win32::Media::Audio::{
    AUDCLNT_E_UNSUPPORTED_FORMAT, AUDCLNT_SHAREMODE_EXCLUSIVE, AUDCLNT_SHAREMODE_SHARED,
    AUDCLNT_STREAMFLAGS_EVENTCALLBACK, IAudioCaptureClient, IAudioClient, IAudioClient3,
    IAudioRenderClient, IMMDevice, WAVEFORMATEX, WAVEFORMATEXTENSIBLE,
};
use windows::Win32::System::Com::{CLSCTX_ALL, CoTaskMemFree};
use windows::core::Interface;

use crate::error::{EngineError, Result, Step};
use crate::format::{
    EXTENSIBLE_EXTRA_BYTES, MixFormat, SUBTYPE_IEEE_FLOAT, SUBTYPE_PCM, SampleKind,
    WAVE_FORMAT_EXTENSIBLE_TAG, WAVE_FORMAT_IEEE_FLOAT_TAG, WAVE_FORMAT_PCM_TAG, convert_frames,
};

use super::com::EventHandle;

/// Default and minimum device periods, in 100-ns units.
#[derive(Debug, Clone, Copy)]
pub struct DevicePeriods {
    pub default_hns: i64,
    pub minimum_hns: i64,
}

fn as_waveformatex(format: &WAVEFORMATEXTENSIBLE) -> *const WAVEFORMATEX {
    ptr::from_ref(format).cast::<WAVEFORMATEX>()
}

/// Reads a `WAVEFORMATEX` (possibly extensible) into a plain description.
fn describe_waveformat(format: *const WAVEFORMATEX) -> MixFormat {
    // SAFETY: callers pass a pointer returned by WASAPI, which points to a valid WAVEFORMATEX.
    let header = unsafe { format.read_unaligned() };
    let tag = header.wFormatTag;
    let is_extensible =
        tag == WAVE_FORMAT_EXTENSIBLE_TAG && header.cbSize >= EXTENSIBLE_EXTRA_BYTES;

    let (sub_format, channel_mask) = if is_extensible {
        // SAFETY: cbSize says the allocation holds the full extensible structure.
        let extensible = unsafe { format.cast::<WAVEFORMATEXTENSIBLE>().read_unaligned() };
        (Some(extensible.SubFormat), extensible.dwChannelMask)
    } else {
        (None, 0)
    };
    let kind = match (tag, sub_format) {
        (WAVE_FORMAT_PCM_TAG, _) => SampleKind::Pcm,
        (WAVE_FORMAT_IEEE_FLOAT_TAG, _) => SampleKind::Float,
        (WAVE_FORMAT_EXTENSIBLE_TAG, Some(sub)) if sub == SUBTYPE_PCM => SampleKind::Pcm,
        (WAVE_FORMAT_EXTENSIBLE_TAG, Some(sub)) if sub == SUBTYPE_IEEE_FLOAT => SampleKind::Float,
        (other, _) => SampleKind::Other(other),
    };
    MixFormat {
        sample_rate: header.nSamplesPerSec,
        channels: header.nChannels,
        bits_per_sample: header.wBitsPerSample,
        kind,
        channel_mask,
    }
}

/// An `IAudioClient` activated on one endpoint.
pub struct AudioClient {
    client: IAudioClient,
}

impl AudioClient {
    pub fn activate(device: &IMMDevice) -> Result<Self> {
        // SAFETY: no activation parameters are passed; the requested interface is IAudioClient.
        let client = unsafe { device.Activate::<IAudioClient>(CLSCTX_ALL, None) }
            .step("IMMDevice::Activate(IAudioClient)")?;
        Ok(Self { client })
    }

    pub fn mix_format(&self) -> Result<MixFormat> {
        // SAFETY: plain COM call; the returned allocation is freed below with CoTaskMemFree.
        let format = unsafe { self.client.GetMixFormat() }.step("IAudioClient::GetMixFormat")?;
        if format.is_null() {
            return Err(EngineError::Windows {
                step: "IAudioClient::GetMixFormat".to_owned(),
                hresult: 0x8000_4003,
                message: "returned a null format".to_owned(),
            });
        }
        let description = describe_waveformat(format.cast_const());
        // SAFETY: GetMixFormat documents CoTaskMemFree as the release function; freed once.
        unsafe { CoTaskMemFree(Some(format.cast::<c_void>().cast_const())) };
        Ok(description)
    }

    pub fn device_periods(&self) -> Result<DevicePeriods> {
        let (mut default_hns, mut minimum_hns) = (0i64, 0i64);
        // SAFETY: both out-pointers refer to live locals.
        unsafe {
            self.client
                .GetDevicePeriod(Some(&mut default_hns), Some(&mut minimum_hns))
        }
        .step("IAudioClient::GetDevicePeriod")?;
        Ok(DevicePeriods {
            default_hns,
            minimum_hns,
        })
    }

    /// Engine period of an initialised shared stream in frames at `stream_rate`, if the driver
    /// reports it. Windows counts the period in frames of the engine's own format, which differs
    /// from the stream's rate when the stream relies on automatic conversion.
    pub fn current_engine_period_frames(&self, stream_rate: u32) -> Option<u32> {
        let client3 = self.client.cast::<IAudioClient3>().ok()?;
        let mut format: *mut WAVEFORMATEX = ptr::null_mut();
        let mut period_frames = 0u32;
        // SAFETY: both out-pointers refer to live locals.
        unsafe { client3.GetCurrentSharedModeEnginePeriod(&mut format, &mut period_frames) }
            .ok()?;
        if format.is_null() {
            return Some(period_frames);
        }
        let engine_rate = describe_waveformat(format.cast_const()).sample_rate;
        // SAFETY: the format returned by this call is CoTaskMem-allocated and owned by us.
        unsafe { CoTaskMemFree(Some(format.cast::<c_void>().cast_const())) };
        Some(convert_frames(period_frames, engine_rate, stream_rate))
    }

    /// Event-driven shared-mode initialisation with the given buffer duration.
    pub fn initialize_shared(
        &self,
        extra_flags: u32,
        buffer_duration_hns: i64,
        format: &WAVEFORMATEXTENSIBLE,
    ) -> Result<()> {
        // SAFETY: `format` is a valid, fully initialised structure that outlives the call.
        unsafe {
            self.client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_EVENTCALLBACK | extra_flags,
                buffer_duration_hns,
                0,
                as_waveformatex(format),
                None,
            )
        }
        .step("IAudioClient::Initialize (shared)")
    }

    /// Whether the device accepts `format` in exclusive mode. Unsupported formats, including the
    /// `S_FALSE` "closest match" answer, give `Ok(false)`.
    pub fn is_exclusive_format_supported(&self, format: &WAVEFORMATEXTENSIBLE) -> Result<bool> {
        // SAFETY: `format` is valid for the call; exclusive mode takes no closest-match pointer.
        let result = unsafe {
            self.client.IsFormatSupported(
                AUDCLNT_SHAREMODE_EXCLUSIVE,
                as_waveformatex(format),
                None,
            )
        };
        if result == AUDCLNT_E_UNSUPPORTED_FORMAT || result == S_FALSE {
            return Ok(false);
        }
        result
            .ok()
            .step("IAudioClient::IsFormatSupported (exclusive)")?;
        Ok(true)
    }

    /// Event-driven exclusive initialisation; the periodicity must equal the buffer duration.
    /// The raw error is returned so callers can react to `AUDCLNT_E_BUFFER_SIZE_NOT_ALIGNED`.
    pub fn initialize_exclusive(
        &self,
        buffer_duration_hns: i64,
        format: &WAVEFORMATEXTENSIBLE,
    ) -> windows::core::Result<()> {
        // SAFETY: `format` is a valid, fully initialised structure that outlives the call.
        unsafe {
            self.client.Initialize(
                AUDCLNT_SHAREMODE_EXCLUSIVE,
                AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
                buffer_duration_hns,
                buffer_duration_hns,
                as_waveformatex(format),
                None,
            )
        }
    }

    pub fn set_event_handle(&self, event: &EventHandle) -> Result<()> {
        // SAFETY: the event handle is valid and outlives the client in every caller.
        unsafe { self.client.SetEventHandle(event.handle()) }.step("IAudioClient::SetEventHandle")
    }

    pub fn buffer_size_frames(&self) -> Result<u32> {
        // SAFETY: plain COM call on an initialised (or alignment-failed) client.
        unsafe { self.client.GetBufferSize() }.step("IAudioClient::GetBufferSize")
    }

    pub fn start(&self) -> windows::core::Result<()> {
        // SAFETY: plain COM call on an initialised client.
        unsafe { self.client.Start() }
    }

    pub fn stop(&self) -> windows::core::Result<()> {
        // SAFETY: plain COM call on an initialised client.
        unsafe { self.client.Stop() }
    }

    pub fn current_padding_frames(&self) -> windows::core::Result<u32> {
        // SAFETY: plain COM call on an initialised client.
        unsafe { self.client.GetCurrentPadding() }
    }

    pub fn capture_service(&self) -> Result<IAudioCaptureClient> {
        // SAFETY: plain COM call on an initialised client.
        unsafe { self.client.GetService::<IAudioCaptureClient>() }
            .step("IAudioClient::GetService(IAudioCaptureClient)")
    }

    pub fn render_service(&self) -> Result<IAudioRenderClient> {
        // SAFETY: plain COM call on an initialised client.
        unsafe { self.client.GetService::<IAudioRenderClient>() }
            .step("IAudioClient::GetService(IAudioRenderClient)")
    }
}

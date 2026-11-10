//! Thin safe wrappers around the COM / WASAPI calls used by the probe.
//!
//! Every `unsafe` block is as small as possible and justified by a `SAFETY` comment. Shared mode
//! is the only mode available to capture streams. Exclusive mode exists for one purpose, the
//! opt-in render stream of a virtual cable, and every wrapper that touches it demands an
//! [`ExclusiveRenderPermit`], which can only be obtained for a CABLE render endpoint.

use std::ffi::c_void;
use std::ptr;

use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::{CloseHandle, HANDLE, S_FALSE, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{
    AUDCLNT_BUFFERFLAGS_DATA_DISCONTINUITY, AUDCLNT_BUFFERFLAGS_SILENT,
    AUDCLNT_BUFFERFLAGS_TIMESTAMP_ERROR, AUDCLNT_E_UNSUPPORTED_FORMAT, AUDCLNT_SHAREMODE_EXCLUSIVE,
    AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_EVENTCALLBACK, DEVICE_STATE_ACTIVE, EDataFlow,
    IAudioCaptureClient, IAudioClient, IAudioClient3, IAudioRenderClient, IMMDevice,
    IMMDeviceEnumerator, MMDeviceEnumerator, WAVEFORMATEX, WAVEFORMATEXTENSIBLE, eCapture, eRender,
};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
    CoUninitialize, STGM_READ,
};
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::System::Threading::{
    AvRevertMmThreadCharacteristics, AvSetMmThreadCharacteristicsW, CreateEventW,
    WaitForSingleObject,
};
use windows::core::{HSTRING, Interface, PCWSTR, PWSTR, w};

use crate::error::{Context, ProbeError, Result};
use crate::exclusive::ExclusiveRenderPermit;
use crate::flow::Flow;
use crate::format::{StreamFormat, read_waveformat};
use crate::units::ticks_to_hns;

const MMCSS_TASK_NAME: PCWSTR = w!("Pro Audio");

fn data_flow(flow: Flow) -> EDataFlow {
    match flow {
        Flow::Capture => eCapture,
        Flow::Render => eRender,
    }
}

fn as_waveformatex(format: &WAVEFORMATEXTENSIBLE) -> *const WAVEFORMATEX {
    ptr::from_ref(format).cast::<WAVEFORMATEX>()
}

// ---------------------------------------------------------------------------------------------
// COM lifetime, events, MMCSS
// ---------------------------------------------------------------------------------------------

/// Keeps COM initialised (MTA) on the current thread until dropped.
pub struct ComGuard(());

impl ComGuard {
    pub fn init_mta() -> Result<Self> {
        // SAFETY: plain FFI call; the matching CoUninitialize runs in Drop on the same thread.
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }
            .ok()
            .context("CoInitializeEx")?;
        Ok(Self(()))
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        // SAFETY: balances the successful CoInitializeEx performed in `init_mta`.
        unsafe { CoUninitialize() };
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WaitOutcome {
    Signaled,
    TimedOut,
    Failed,
}

/// Auto-reset Win32 event used as the WASAPI buffer-ready notification.
pub struct EventHandle(HANDLE);

impl EventHandle {
    pub fn create() -> Result<Self> {
        // SAFETY: no security attributes and no name are passed; the handle is owned by `Self`.
        let handle =
            unsafe { CreateEventW(None, false, false, PCWSTR::null()) }.context("CreateEventW")?;
        Ok(Self(handle))
    }

    pub fn handle(&self) -> HANDLE {
        self.0
    }

    pub fn wait(&self, timeout_ms: u32) -> WaitOutcome {
        // SAFETY: `self.0` is a valid event handle for the whole lifetime of `self`.
        let result = unsafe { WaitForSingleObject(self.0, timeout_ms) };
        match result {
            WAIT_OBJECT_0 => WaitOutcome::Signaled,
            WAIT_TIMEOUT => WaitOutcome::TimedOut,
            _ => WaitOutcome::Failed,
        }
    }
}

impl Drop for EventHandle {
    fn drop(&mut self) {
        // SAFETY: the handle was created by `create` and is closed exactly once here.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// Registration of the current thread with MMCSS as "Pro Audio", reverted on drop.
pub struct MmcssRegistration(HANDLE);

impl MmcssRegistration {
    pub fn register_pro_audio() -> Result<Self> {
        let mut task_index = 0u32;
        // SAFETY: the task name is a static NUL-terminated string and `task_index` outlives the call.
        let handle = unsafe { AvSetMmThreadCharacteristicsW(MMCSS_TASK_NAME, &mut task_index) }
            .context("AvSetMmThreadCharacteristicsW(\"Pro Audio\")")?;
        Ok(Self(handle))
    }
}

impl Drop for MmcssRegistration {
    fn drop(&mut self) {
        // SAFETY: the handle comes from AvSetMmThreadCharacteristicsW and is reverted once.
        let _ = unsafe { AvRevertMmThreadCharacteristics(self.0) };
    }
}

// ---------------------------------------------------------------------------------------------
// Endpoint enumeration
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct Endpoint {
    pub flow: Flow,
    pub id: String,
    pub name: String,
}

pub fn create_enumerator() -> Result<IMMDeviceEnumerator> {
    // SAFETY: COM is initialised on this thread by the caller's `ComGuard`; the CLSID is constant.
    let enumerator: IMMDeviceEnumerator =
        unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
            .context("create IMMDeviceEnumerator")?;
    Ok(enumerator)
}

/// Lists the active endpoints of one direction, in the order Windows reports them.
pub fn list_endpoints(enumerator: &IMMDeviceEnumerator, flow: Flow) -> Result<Vec<Endpoint>> {
    // SAFETY: plain COM call on a live enumerator.
    let collection = unsafe { enumerator.EnumAudioEndpoints(data_flow(flow), DEVICE_STATE_ACTIVE) }
        .context("EnumAudioEndpoints")?;
    // SAFETY: plain COM call on a live collection.
    let count = unsafe { collection.GetCount() }.context("IMMDeviceCollection::GetCount")?;

    let mut endpoints = Vec::new();
    for index in 0..count {
        // SAFETY: `index` is below the count just reported by the collection.
        let device = unsafe { collection.Item(index) }.context("IMMDeviceCollection::Item")?;
        endpoints.push(Endpoint {
            flow,
            id: endpoint_id(&device)?,
            name: friendly_name(&device).unwrap_or_else(|error| format!("<unknown name: {error}>")),
        });
    }
    Ok(endpoints)
}

pub fn open_endpoint(enumerator: &IMMDeviceEnumerator, id: &str) -> Result<IMMDevice> {
    let wide_id = HSTRING::from(id);
    // SAFETY: `wide_id` is a NUL-terminated UTF-16 string that outlives the call.
    unsafe { enumerator.GetDevice(&wide_id) }.context("IMMDeviceEnumerator::GetDevice")
}

fn endpoint_id(device: &IMMDevice) -> Result<String> {
    // SAFETY: plain COM call; on success the returned string is owned by the caller.
    let raw: PWSTR = unsafe { device.GetId() }.context("IMMDevice::GetId")?;
    // SAFETY: `raw` is a valid NUL-terminated UTF-16 string allocated by COM.
    let id = unsafe { raw.to_string() };
    // SAFETY: GetId documents that the caller releases the string with CoTaskMemFree, once.
    unsafe { CoTaskMemFree(Some(raw.0.cast::<c_void>().cast_const())) };
    id.map_err(|error| ProbeError::new(format!("endpoint id is not valid UTF-16: {error}")))
}

fn friendly_name(device: &IMMDevice) -> Result<String> {
    // SAFETY: plain COM call on a live device.
    let store = unsafe { device.OpenPropertyStore(STGM_READ) }.context("OpenPropertyStore")?;
    // SAFETY: the key is a valid constant and the store is alive.
    let value = unsafe { store.GetValue(&PKEY_Device_FriendlyName) }
        .context("IPropertyStore::GetValue(FriendlyName)")?;
    Ok(value.to_string())
}

pub fn activate<T: Interface>(device: &IMMDevice) -> Result<T> {
    // SAFETY: no activation parameters are passed; the requested interface is chosen by `T`.
    unsafe { device.Activate::<T>(CLSCTX_ALL, None) }.map_err(ProbeError::from)
}

// ---------------------------------------------------------------------------------------------
// Formats and periods
// ---------------------------------------------------------------------------------------------

/// Owner of the `WAVEFORMATEX` allocated by `IAudioClient::GetMixFormat`.
pub struct MixFormat(*mut WAVEFORMATEX);

impl MixFormat {
    pub fn query(client: &IAudioClient) -> Result<Self> {
        // SAFETY: plain COM call; the returned allocation is owned by `Self` and freed in Drop.
        let format = unsafe { client.GetMixFormat() }.context("IAudioClient::GetMixFormat")?;
        if format.is_null() {
            return Err(ProbeError::new("GetMixFormat returned a null format"));
        }
        Ok(Self(format))
    }

    pub fn as_ptr(&self) -> *const WAVEFORMATEX {
        self.0.cast_const()
    }

    pub fn describe(&self) -> StreamFormat {
        // SAFETY: `self.0` is non-null and was allocated by WASAPI as a complete format structure.
        unsafe { read_waveformat(self.as_ptr()) }
    }
}

impl Drop for MixFormat {
    fn drop(&mut self) {
        // SAFETY: GetMixFormat documents CoTaskMemFree as the release function.
        unsafe { CoTaskMemFree(Some(self.0.cast::<c_void>().cast_const())) };
    }
}

#[derive(Debug, Clone, Copy)]
pub struct DevicePeriods {
    pub default_hns: i64,
    pub minimum_hns: i64,
}

pub fn device_periods(client: &IAudioClient) -> Result<DevicePeriods> {
    let (mut default_hns, mut minimum_hns) = (0i64, 0i64);
    // SAFETY: both out-pointers refer to live locals.
    unsafe { client.GetDevicePeriod(Some(&mut default_hns), Some(&mut minimum_hns)) }
        .context("IAudioClient::GetDevicePeriod")?;
    Ok(DevicePeriods {
        default_hns,
        minimum_hns,
    })
}

/// Shared-mode engine periods (frames) reported by `IAudioClient3`.
#[derive(Debug, Clone, Copy)]
pub struct EnginePeriods {
    pub default_frames: u32,
    pub fundamental_frames: u32,
    pub minimum_frames: u32,
    pub maximum_frames: u32,
}

pub fn engine_periods(
    client: &IAudioClient3,
    format: *const WAVEFORMATEX,
) -> Result<EnginePeriods> {
    let (mut default_frames, mut fundamental_frames, mut minimum_frames, mut maximum_frames) =
        (0u32, 0u32, 0u32, 0u32);
    // SAFETY: `format` points to a valid format (guaranteed by callers holding a MixFormat or a
    // WAVEFORMATEXTENSIBLE) and all out-pointers refer to live locals.
    unsafe {
        client.GetSharedModeEnginePeriod(
            format,
            &mut default_frames,
            &mut fundamental_frames,
            &mut minimum_frames,
            &mut maximum_frames,
        )
    }
    .context("IAudioClient3::GetSharedModeEnginePeriod")?;
    Ok(EnginePeriods {
        default_frames,
        fundamental_frames,
        minimum_frames,
        maximum_frames,
    })
}

/// Engine period currently in use by an initialised shared-mode stream, if the driver tells.
pub fn current_engine_period_frames(client: &IAudioClient) -> Option<u32> {
    let client3 = client.cast::<IAudioClient3>().ok()?;
    let mut format: *mut WAVEFORMATEX = ptr::null_mut();
    let mut period_frames = 0u32;
    // SAFETY: both out-pointers refer to live locals.
    unsafe { client3.GetCurrentSharedModeEnginePeriod(&mut format, &mut period_frames) }.ok()?;
    if !format.is_null() {
        // SAFETY: the format returned by this call is CoTaskMem-allocated and owned by us.
        unsafe { CoTaskMemFree(Some(format.cast::<c_void>().cast_const())) };
    }
    Some(period_frames)
}

// ---------------------------------------------------------------------------------------------
// Shared-mode stream initialisation and control (never exclusive)
// ---------------------------------------------------------------------------------------------

/// Regular shared-mode initialisation with the given buffer duration.
pub fn initialize_shared(
    client: &IAudioClient,
    stream_flags: u32,
    buffer_duration_hns: i64,
    format: &WAVEFORMATEXTENSIBLE,
) -> Result<()> {
    // SAFETY: `format` is a valid, fully initialised structure that outlives the call.
    unsafe {
        client.Initialize(
            AUDCLNT_SHAREMODE_SHARED,
            stream_flags,
            buffer_duration_hns,
            0,
            as_waveformatex(format),
            None,
        )
    }
    .context("IAudioClient::Initialize (shared)")
}

/// Low-latency shared-mode initialisation at the minimum engine period; returns that period.
pub fn initialize_shared_low_latency(
    client: &IAudioClient,
    stream_flags: u32,
    format: &WAVEFORMATEXTENSIBLE,
) -> Result<u32> {
    let client3 = client
        .cast::<IAudioClient3>()
        .context("IAudioClient3 is not available on this endpoint")?;
    let periods = engine_periods(&client3, as_waveformatex(format))?;
    // SAFETY: `format` is valid for the call and the period comes from the engine's own limits.
    unsafe {
        client3.InitializeSharedAudioStream(
            stream_flags,
            periods.minimum_frames,
            as_waveformatex(format),
            None,
        )
    }
    .context("IAudioClient3::InitializeSharedAudioStream")?;
    Ok(periods.minimum_frames)
}

// ---------------------------------------------------------------------------------------------
// Exclusive-mode render (virtual cable only, guarded by an ExclusiveRenderPermit)
// ---------------------------------------------------------------------------------------------

/// Asks the device whether it accepts `format` in exclusive mode. Unsupported formats (including
/// the `S_FALSE` "closest match" answer) give `Ok(false)`; any other failure is an error.
pub fn is_exclusive_format_supported(
    client: &IAudioClient,
    _permit: &ExclusiveRenderPermit,
    format: &WAVEFORMATEXTENSIBLE,
) -> Result<bool> {
    // SAFETY: `format` is a valid, fully initialised structure that outlives the call; exclusive
    // mode requires no closest-match out-pointer, so none is passed.
    let result = unsafe {
        client.IsFormatSupported(AUDCLNT_SHAREMODE_EXCLUSIVE, as_waveformatex(format), None)
    };
    if result == AUDCLNT_E_UNSUPPORTED_FORMAT || result == S_FALSE {
        return Ok(false);
    }
    result
        .ok()
        .context("IAudioClient::IsFormatSupported (exclusive)")?;
    Ok(true)
}

/// Event-driven exclusive initialisation. In exclusive event mode the periodicity must equal
/// the buffer duration. The raw error is returned so callers can react to
/// `AUDCLNT_E_BUFFER_SIZE_NOT_ALIGNED`.
pub fn initialize_exclusive_render(
    client: &IAudioClient,
    _permit: &ExclusiveRenderPermit,
    buffer_duration_hns: i64,
    format: &WAVEFORMATEXTENSIBLE,
) -> windows::core::Result<()> {
    // SAFETY: `format` is a valid, fully initialised structure that outlives the call. The
    // permit proves the client was activated on a virtual-cable render endpoint.
    unsafe {
        client.Initialize(
            AUDCLNT_SHAREMODE_EXCLUSIVE,
            AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
            buffer_duration_hns,
            buffer_duration_hns,
            as_waveformatex(format),
            None,
        )
    }
}

pub fn set_event_handle(client: &IAudioClient, event: &EventHandle) -> Result<()> {
    // SAFETY: the event handle is valid and outlives the client in every caller.
    unsafe { client.SetEventHandle(event.handle()) }.context("IAudioClient::SetEventHandle")
}

pub fn buffer_size_frames(client: &IAudioClient) -> Result<u32> {
    // SAFETY: plain COM call on an initialised client.
    unsafe { client.GetBufferSize() }.context("IAudioClient::GetBufferSize")
}

pub fn stream_latency_hns(client: &IAudioClient) -> Result<i64> {
    // SAFETY: plain COM call on an initialised client.
    unsafe { client.GetStreamLatency() }.context("IAudioClient::GetStreamLatency")
}

pub fn start_stream(client: &IAudioClient) -> windows::core::Result<()> {
    // SAFETY: plain COM call on an initialised client.
    unsafe { client.Start() }
}

pub fn stop_stream(client: &IAudioClient) -> windows::core::Result<()> {
    // SAFETY: plain COM call on an initialised client.
    unsafe { client.Stop() }
}

pub fn current_padding_frames(client: &IAudioClient) -> windows::core::Result<u32> {
    // SAFETY: plain COM call on an initialised client.
    unsafe { client.GetCurrentPadding() }
}

pub fn capture_service(client: &IAudioClient) -> Result<IAudioCaptureClient> {
    // SAFETY: plain COM call on an initialised client.
    unsafe { client.GetService::<IAudioCaptureClient>() }.context("GetService(IAudioCaptureClient)")
}

pub fn render_service(client: &IAudioClient) -> Result<IAudioRenderClient> {
    // SAFETY: plain COM call on an initialised client.
    unsafe { client.GetService::<IAudioRenderClient>() }.context("GetService(IAudioRenderClient)")
}

// ---------------------------------------------------------------------------------------------
// Endpoint volume (read-only) and the common QPC clock
// ---------------------------------------------------------------------------------------------

/// Snapshot of an endpoint's mute flag and master volume.
#[derive(Debug, Clone, Copy)]
pub struct VolumeState {
    pub muted: bool,
    pub scalar: f32,
    pub decibels: f32,
}

impl PartialEq for VolumeState {
    /// Bitwise comparison of the floats, so a NaN reported twice is not a change.
    fn eq(&self, other: &Self) -> bool {
        self.muted == other.muted
            && self.scalar.to_bits() == other.scalar.to_bits()
            && self.decibels.to_bits() == other.decibels.to_bits()
    }
}

/// Read-only view of `IAudioEndpointVolume`: no `Set*` method is ever called.
pub struct EndpointVolume(IAudioEndpointVolume);

impl EndpointVolume {
    pub fn open(device: &IMMDevice) -> Result<Self> {
        Ok(Self(activate::<IAudioEndpointVolume>(device)?))
    }

    pub fn read(&self) -> Result<VolumeState> {
        // SAFETY: plain COM getter on a live interface.
        let muted = unsafe { self.0.GetMute() }.context("IAudioEndpointVolume::GetMute")?;
        // SAFETY: plain COM getter on a live interface.
        let scalar = unsafe { self.0.GetMasterVolumeLevelScalar() }
            .context("IAudioEndpointVolume::GetMasterVolumeLevelScalar")?;
        // SAFETY: plain COM getter on a live interface.
        let decibels = unsafe { self.0.GetMasterVolumeLevel() }
            .context("IAudioEndpointVolume::GetMasterVolumeLevel")?;
        Ok(VolumeState {
            muted: muted.as_bool(),
            scalar,
            decibels,
        })
    }
}

/// `QueryPerformanceCounter` expressed in 100-ns units, the unit WASAPI uses for QPC positions.
#[derive(Debug, Clone, Copy)]
pub struct QpcClock {
    frequency: i64,
}

impl QpcClock {
    pub fn new() -> Result<Self> {
        let mut frequency = 0i64;
        // SAFETY: the out-pointer refers to a live local.
        unsafe { QueryPerformanceFrequency(&mut frequency) }
            .context("QueryPerformanceFrequency")?;
        if frequency <= 0 {
            return Err(ProbeError::new("QueryPerformanceFrequency returned zero"));
        }
        Ok(Self { frequency })
    }

    /// Current QPC time in 100-ns units; real-time safe (no allocation, no locks).
    pub fn now_hns(&self) -> u64 {
        let mut ticks = 0i64;
        // SAFETY: the out-pointer refers to a live local; the call cannot fail on Windows 10+.
        let _ = unsafe { QueryPerformanceCounter(&mut ticks) };
        ticks_to_hns(ticks, self.frequency)
    }
}

// ---------------------------------------------------------------------------------------------
// Packet access (used on the real-time threads: no allocation, no locks)
// ---------------------------------------------------------------------------------------------

/// Frames available to read from a capture client; zero when the buffer is empty.
pub fn next_packet_frames(client: &IAudioCaptureClient) -> windows::core::Result<u32> {
    // SAFETY: plain COM call on an initialised capture client.
    unsafe { client.GetNextPacketSize() }
}

/// A mapped capture packet, released back to WASAPI on drop.
pub struct CapturePacket<'a> {
    client: &'a IAudioCaptureClient,
    data: *const f32,
    frames: u32,
    flags: u32,
    qpc_position_hns: u64,
}

impl<'a> CapturePacket<'a> {
    /// Maps the next packet; `Ok(None)` when WASAPI reports an empty buffer.
    pub fn acquire(client: &'a IAudioCaptureClient) -> windows::core::Result<Option<Self>> {
        let mut data: *mut u8 = ptr::null_mut();
        let mut frames = 0u32;
        let mut flags = 0u32;
        let mut qpc_position_hns = 0u64;
        // SAFETY: all out-pointers refer to live locals; a successful call is paired with
        // ReleaseBuffer in `Drop`.
        unsafe {
            client.GetBuffer(
                &mut data,
                &mut frames,
                &mut flags,
                None,
                Some(&mut qpc_position_hns),
            )
        }?;
        if frames == 0 || data.is_null() {
            return Ok(None);
        }
        Ok(Some(Self {
            client,
            data: data.cast_const().cast::<f32>(),
            frames,
            flags,
            qpc_position_hns,
        }))
    }

    pub fn frames(&self) -> usize {
        self.frames as usize
    }

    pub fn is_silent(&self) -> bool {
        self.flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0
    }

    pub fn has_discontinuity(&self) -> bool {
        self.flags & AUDCLNT_BUFFERFLAGS_DATA_DISCONTINUITY.0 as u32 != 0
    }

    /// QPC time (100-ns units) at which the device recorded the first frame of the packet, or
    /// `None` when the driver flagged the timestamp as unreliable.
    pub fn qpc_position_hns(&self) -> Option<u64> {
        let flagged = self.flags & AUDCLNT_BUFFERFLAGS_TIMESTAMP_ERROR.0 as u32 != 0;
        if flagged || self.qpc_position_hns == 0 {
            return None;
        }
        Some(self.qpc_position_hns)
    }

    /// Interleaved f32 samples of the packet. The stream is always opened as 32-bit float.
    pub fn samples(&self, channels: usize) -> &[f32] {
        // SAFETY: WASAPI guarantees `frames * channels` f32 samples (the stream format is
        // 32-bit float with `channels` channels) at a suitably aligned address, valid until
        // ReleaseBuffer, which only happens in `Drop` after this borrow ends.
        unsafe { std::slice::from_raw_parts(self.data, self.frames as usize * channels) }
    }
}

impl Drop for CapturePacket<'_> {
    fn drop(&mut self) {
        // SAFETY: releases exactly the frames obtained by the matching GetBuffer.
        let _ = unsafe { self.client.ReleaseBuffer(self.frames) };
    }
}

/// A mapped render buffer, released (with its flags) back to WASAPI on drop.
pub struct RenderPacket<'a> {
    client: &'a IAudioRenderClient,
    data: *mut u8,
    frames: u32,
    flags: u32,
}

impl<'a> RenderPacket<'a> {
    pub fn acquire(client: &'a IAudioRenderClient, frames: u32) -> windows::core::Result<Self> {
        // SAFETY: a successful call is paired with ReleaseBuffer in `Drop`.
        let data = unsafe { client.GetBuffer(frames) }?;
        Ok(Self {
            client,
            data,
            frames,
            flags: 0,
        })
    }

    /// Tells the engine to treat the packet as silence, whatever it contains.
    pub fn mark_silent(&mut self) {
        self.flags |= AUDCLNT_BUFFERFLAGS_SILENT.0 as u32;
    }

    /// Writable interleaved f32 samples of the packet.
    pub fn samples_mut(&mut self, channels: usize) -> &mut [f32] {
        // SAFETY: WASAPI hands out `frames * channels` f32 samples (32-bit float stream with
        // `channels` channels), exclusively ours until ReleaseBuffer in `Drop`.
        unsafe {
            std::slice::from_raw_parts_mut(self.data.cast::<f32>(), self.frames as usize * channels)
        }
    }

    /// Writable raw bytes of the packet, for exclusive streams whose sample format is not f32.
    pub fn bytes_mut(&mut self, bytes_per_frame: usize) -> &mut [u8] {
        // SAFETY: WASAPI hands out `frames * nBlockAlign` bytes, exclusively ours until
        // ReleaseBuffer in `Drop`; callers pass the stream's `nBlockAlign` as `bytes_per_frame`.
        unsafe { std::slice::from_raw_parts_mut(self.data, self.frames as usize * bytes_per_frame) }
    }
}

impl Drop for RenderPacket<'_> {
    fn drop(&mut self) {
        // SAFETY: releases exactly the frames obtained by the matching GetBuffer.
        let _ = unsafe { self.client.ReleaseBuffer(self.frames, self.flags) };
    }
}

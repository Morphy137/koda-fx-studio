//! Process-loopback capture: everything the PC plays except one process tree.
//!
//! `ActivateAudioInterfaceAsync` on `VAD\Process_Loopback` takes an `AUDIOCLIENT_ACTIVATION_PARAMS`
//! wrapped in a `VT_BLOB` `PROPVARIANT` and reports completion through an agile COM callback,
//! which only signals a channel; the waiting thread then calls `GetActivateResult` itself.
//! Ported from `tools/loopback-probe` (Phase 0, `docs/research/phase-0.md`), where the
//! behaviour was measured: the exclude mode captures every other process on every output
//! device, packets are 10 ms, `GetMixFormat` is not implemented (the app picks the format), and
//! a stream that opens elsewhere can skip ~20 ms of clock without a discontinuity flag, which
//! only the QPC timestamps reveal.

use std::mem::{ManuallyDrop, size_of};
use std::ptr;
use std::sync::mpsc::{self, RecvTimeoutError, SyncSender};
use std::time::Duration;

use windows::Win32::Media::Audio::{
    AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_BUFFERFLAGS_TIMESTAMP_ERROR, AUDCLNT_SHAREMODE_SHARED,
    AUDCLNT_STREAMFLAGS_EVENTCALLBACK, AUDCLNT_STREAMFLAGS_LOOPBACK, AUDIOCLIENT_ACTIVATION_PARAMS,
    AUDIOCLIENT_ACTIVATION_PARAMS_0, AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
    AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS, ActivateAudioInterfaceAsync,
    IActivateAudioInterfaceAsyncOperation, IActivateAudioInterfaceCompletionHandler,
    IActivateAudioInterfaceCompletionHandler_Impl, IAudioCaptureClient, IAudioClient,
    PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE, VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
    WAVEFORMATEX,
};
use windows::Win32::System::Com::BLOB;
use windows::Win32::System::Com::StructuredStorage::{
    PROPVARIANT, PROPVARIANT_0, PROPVARIANT_0_0, PROPVARIANT_0_0_0,
};
use windows::Win32::System::Variant::VT_BLOB;
use windows::core::{HRESULT, IUnknown, Interface, Ref, implement};

use super::com::EventHandle;
use crate::error::{EngineError, Result, Step};
use crate::format::WAVE_FORMAT_IEEE_FLOAT_TAG;

/// Activation normally completes in a few milliseconds; this only guards against a hang.
const ACTIVATION_TIMEOUT: Duration = Duration::from_secs(5);
/// Shared-mode buffer duration (20 ms), as in Microsoft's ApplicationLoopback sample.
const BUFFER_DURATION_HNS: i64 = 200_000;
const FLOAT_BITS: u16 = 32;
/// E_FAIL, reported when activation hangs or returns nothing.
const E_FAIL_BITS: u32 = 0x8000_4005;

fn exclude_tree_params(pid: u32) -> AUDIOCLIENT_ACTIVATION_PARAMS {
    AUDIOCLIENT_ACTIVATION_PARAMS {
        ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
        Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 {
            ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
                TargetProcessId: pid,
                ProcessLoopbackMode: PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE,
            },
        },
    }
}

/// The activation parameters and the `VT_BLOB` `PROPVARIANT` that points to them, both boxed so
/// their addresses stay fixed. They are owned by the completion handler: Windows keeps a
/// reference to the handler until the asynchronous activation completes, so they stay alive
/// even when we stop waiting after [`ACTIVATION_TIMEOUT`] and the activation is still pending.
///
/// The variant must never reach `PropVariantClear`: the `windows` crate implements
/// `Drop for PROPVARIANT` with it, which would `CoTaskMemFree` the boxed parameters. Hence the
/// `ManuallyDrop`.
struct ActivationBlob {
    _params: Box<AUDIOCLIENT_ACTIVATION_PARAMS>,
    variant: Box<ManuallyDrop<PROPVARIANT>>,
}

impl ActivationBlob {
    fn new(params: AUDIOCLIENT_ACTIVATION_PARAMS) -> Self {
        let params = Box::new(params);
        let blob = BLOB {
            // The struct is 12 bytes; the cast cannot truncate.
            cbSize: size_of::<AUDIOCLIENT_ACTIVATION_PARAMS>() as u32,
            // Windows only reads the blob; the mutable pointer type is imposed by the C struct.
            pBlobData: ptr::from_ref(&*params).cast::<u8>().cast_mut(),
        };
        let variant = Box::new(ManuallyDrop::new(PROPVARIANT {
            Anonymous: PROPVARIANT_0 {
                Anonymous: ManuallyDrop::new(PROPVARIANT_0_0 {
                    vt: VT_BLOB,
                    wReserved1: 0,
                    wReserved2: 0,
                    wReserved3: 0,
                    Anonymous: PROPVARIANT_0_0_0 { blob },
                }),
            },
        }));
        Self {
            _params: params,
            variant,
        }
    }

    /// Stable for the blob's whole life: the variant lives in its own heap allocation.
    fn as_ptr(&self) -> *const PROPVARIANT {
        &**self.variant
    }
}

/// Completion callback. `#[implement]` makes it agile, as `ActivateAudioInterfaceAsync` requires.
#[implement(IActivateAudioInterfaceCompletionHandler)]
struct ActivationCompletion {
    completed: SyncSender<()>,
    /// Kept alive with the handler; see [`ActivationBlob`].
    _blob: ActivationBlob,
}

impl IActivateAudioInterfaceCompletionHandler_Impl for ActivationCompletion_Impl {
    fn ActivateCompleted(
        &self,
        _operation: Ref<IActivateAudioInterfaceAsyncOperation>,
    ) -> windows::core::Result<()> {
        // A full channel or a gone receiver only means nobody is waiting any more.
        let _ = self.completed.try_send(());
        Ok(())
    }
}

fn activation_failure(step: &str) -> EngineError {
    EngineError::Windows {
        step: step.to_owned(),
        hresult: E_FAIL_BITS,
        message: "process loopback activation did not complete".to_owned(),
    }
}

/// Activates an `IAudioClient` capturing every process except `pid`'s tree. COM (MTA) must be
/// initialised on the calling thread.
fn activate_excluding(pid: u32) -> Result<IAudioClient> {
    let blob = ActivationBlob::new(exclude_tree_params(pid));
    let variant = blob.as_ptr();
    let (completed_sender, completed_receiver) = mpsc::sync_channel(1);
    let handler: IActivateAudioInterfaceCompletionHandler = ActivationCompletion {
        completed: completed_sender,
        _blob: blob,
    }
    .into();

    // SAFETY: the path is a static wide string and `handler` is a live COM object (AddRef'd by
    // the callee until it completes). `variant` points into the blob the handler owns, so it
    // outlives the call and any activation still pending after the timeout below.
    let operation = unsafe {
        ActivateAudioInterfaceAsync(
            VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
            &IAudioClient::IID,
            Some(variant),
            &handler,
        )
    }
    .step("ActivateAudioInterfaceAsync(VAD\\Process_Loopback)")?;

    match completed_receiver.recv_timeout(ACTIVATION_TIMEOUT) {
        Ok(()) => {}
        Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => {
            return Err(activation_failure("process loopback activation"));
        }
    }

    let mut activation_status = HRESULT(0);
    let mut activated: Option<IUnknown> = None;
    // SAFETY: both out-pointers are valid locals for the duration of the call; the returned
    // interface (if any) is owned by `activated` and released on drop.
    unsafe { operation.GetActivateResult(&mut activation_status, &mut activated) }
        .step("IActivateAudioInterfaceAsyncOperation::GetActivateResult")?;
    activation_status
        .ok()
        .step("process loopback activation result")?;
    activated
        .ok_or_else(|| activation_failure("process loopback activation (no interface)"))?
        .cast::<IAudioClient>()
        .step("QueryInterface(IAudioClient)")
}

fn float_format(sample_rate: u32, channels: u16) -> WAVEFORMATEX {
    let block_align = channels * FLOAT_BITS / 8;
    WAVEFORMATEX {
        wFormatTag: WAVE_FORMAT_IEEE_FLOAT_TAG,
        nChannels: channels,
        nSamplesPerSec: sample_rate,
        nAvgBytesPerSec: sample_rate * u32::from(block_align),
        nBlockAlign: block_align,
        wBitsPerSample: FLOAT_BITS,
        cbSize: 0,
    }
}

/// An open, not yet started, process-loopback stream in 32-bit float.
pub struct LoopbackStream {
    client: IAudioClient,
    capture: IAudioCaptureClient,
    event: EventHandle,
}

impl LoopbackStream {
    /// Opens an event-driven loopback of everything except `pid`'s process tree, delivered as
    /// interleaved float at `sample_rate` with `channels` channels (Windows converts).
    pub fn open_excluding(pid: u32, sample_rate: u32, channels: u16) -> Result<Self> {
        let client = activate_excluding(pid)?;
        let format = float_format(sample_rate, channels);
        // SAFETY: `format` is a fully initialised WAVEFORMATEX that outlives the call; shared
        // mode only; no session GUID.
        unsafe {
            client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_LOOPBACK | AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
                BUFFER_DURATION_HNS,
                0,
                &format,
                None,
            )
        }
        .step("IAudioClient::Initialize (process loopback)")?;
        let event = EventHandle::create()?;
        // SAFETY: the event handle lives as long as the stream (both owned by `Self`).
        unsafe { client.SetEventHandle(event.handle()) }.step("IAudioClient::SetEventHandle")?;
        // SAFETY: plain COM call on an initialised client.
        let capture: IAudioCaptureClient =
            unsafe { client.GetService() }.step("GetService(IAudioCaptureClient)")?;
        Ok(Self {
            client,
            capture,
            event,
        })
    }

    pub fn event(&self) -> &EventHandle {
        &self.event
    }

    pub fn start(&self) -> windows::core::Result<()> {
        // SAFETY: plain COM call on an initialised client.
        unsafe { self.client.Start() }
    }

    pub fn stop(&self) {
        // SAFETY: plain COM call; stopping a stopped stream is harmless.
        let _ = unsafe { self.client.Stop() };
    }

    /// Frames waiting in the next packet; zero when the buffer is empty.
    pub fn next_packet_frames(&self) -> windows::core::Result<u32> {
        // SAFETY: plain COM call on an initialised capture client.
        unsafe { self.capture.GetNextPacketSize() }
    }

    /// Maps the next packet; `Ok(None)` when WASAPI reports an empty buffer.
    pub fn acquire(&self) -> windows::core::Result<Option<LoopbackPacket<'_>>> {
        let mut data: *mut u8 = ptr::null_mut();
        let mut frames = 0u32;
        let mut flags = 0u32;
        let mut qpc_position_hns = 0u64;
        // SAFETY: all out-pointers refer to live locals; a successful call is paired with
        // ReleaseBuffer in `Drop`.
        unsafe {
            self.capture.GetBuffer(
                &mut data,
                &mut frames,
                &mut flags,
                None,
                Some(&mut qpc_position_hns),
            )
        }?;
        if frames == 0 {
            return Ok(None);
        }
        Ok(Some(LoopbackPacket {
            capture: &self.capture,
            data: data.cast_const().cast::<f32>(),
            frames,
            flags,
            qpc_position_hns,
        }))
    }
}

impl Drop for LoopbackStream {
    fn drop(&mut self) {
        self.stop();
    }
}

/// A mapped loopback packet, released back to WASAPI on drop.
pub struct LoopbackPacket<'a> {
    capture: &'a IAudioCaptureClient,
    data: *const f32,
    frames: u32,
    flags: u32,
    qpc_position_hns: u64,
}

impl LoopbackPacket<'_> {
    pub fn frames(&self) -> usize {
        self.frames as usize
    }

    /// True when the packet carries no data (flagged silent, or a null buffer).
    pub fn is_silent(&self) -> bool {
        self.data.is_null() || self.flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0
    }

    /// QPC time of the packet's first frame in 100-ns units, when Windows provided a valid one.
    pub fn qpc_position_hns(&self) -> Option<u64> {
        (self.flags & AUDCLNT_BUFFERFLAGS_TIMESTAMP_ERROR.0 as u32 == 0)
            .then_some(self.qpc_position_hns)
    }

    /// Interleaved samples; empty for a silent packet.
    pub fn samples(&self, channels: usize) -> &[f32] {
        if self.is_silent() {
            return &[];
        }
        // SAFETY: WASAPI guarantees `frames * channels` f32 samples (the stream was opened as
        // 32-bit float with `channels` channels) at a suitably aligned address, valid until
        // ReleaseBuffer, which only happens in `Drop` after this borrow ends.
        unsafe { std::slice::from_raw_parts(self.data, self.frames as usize * channels) }
    }
}

impl Drop for LoopbackPacket<'_> {
    fn drop(&mut self) {
        // SAFETY: releases exactly the frames obtained by the matching GetBuffer.
        let _ = unsafe { self.capture.ReleaseBuffer(self.frames) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn activation_params_exclude_the_given_tree() {
        let params = exclude_tree_params(4321);
        assert_eq!(
            params.ActivationType,
            AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK
        );
        // SAFETY: the union has a single variant, initialised just above.
        let loopback = unsafe { params.Anonymous.ProcessLoopbackParams };
        assert_eq!(loopback.TargetProcessId, 4321);
        assert_eq!(
            loopback.ProcessLoopbackMode,
            PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE
        );
    }

    #[test]
    fn blob_variant_points_at_the_params_it_owns() {
        let owned = ActivationBlob::new(exclude_tree_params(1));
        let variant = owned.as_ptr();
        // Moving the owner (into the completion handler) must not move what Windows points to.
        let moved = owned;
        assert_eq!(moved.as_ptr(), variant);
        // SAFETY: the variant was built with the `VT_BLOB` arm just above.
        let (vt, blob) = unsafe {
            let inner = &moved.variant.Anonymous.Anonymous;
            (inner.vt, inner.Anonymous.blob)
        };
        assert_eq!(vt, VT_BLOB);
        assert_eq!(blob.cbSize, 12);
        assert_eq!(
            blob.pBlobData.cast_const(),
            ptr::from_ref(&*moved._params).cast::<u8>()
        );
    }

    #[test]
    fn the_float_format_is_consistent() {
        let format = float_format(48_000, 2);
        let (block_align, bytes_per_second) = (format.nBlockAlign, format.nAvgBytesPerSec);
        assert_eq!(block_align, 8);
        assert_eq!(bytes_per_second, 384_000);
    }
}

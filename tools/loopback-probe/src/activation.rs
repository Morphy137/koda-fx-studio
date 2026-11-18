//! Asynchronous activation of a process-loopback `IAudioClient`.
//!
//! `ActivateAudioInterfaceAsync` on `VAD\Process_Loopback` takes an
//! `AUDIOCLIENT_ACTIVATION_PARAMS` wrapped in a `VT_BLOB` `PROPVARIANT` and reports completion
//! through an agile COM callback. The callback only signals a channel; the waiting thread then
//! calls `GetActivateResult` itself.

use std::marker::PhantomData;
use std::mem::{ManuallyDrop, size_of};
use std::sync::mpsc::{self, RecvTimeoutError, SyncSender};
use std::time::Duration;

use windows::Win32::Media::Audio::{
    AUDIOCLIENT_ACTIVATION_PARAMS, AUDIOCLIENT_ACTIVATION_PARAMS_0,
    AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK, AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS,
    ActivateAudioInterfaceAsync, IActivateAudioInterfaceAsyncOperation,
    IActivateAudioInterfaceCompletionHandler, IActivateAudioInterfaceCompletionHandler_Impl,
    IAudioClient, PROCESS_LOOPBACK_MODE, PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE,
    PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE, VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
};
use windows::Win32::System::Com::BLOB;
use windows::Win32::System::Com::StructuredStorage::{
    PROPVARIANT, PROPVARIANT_0, PROPVARIANT_0_0, PROPVARIANT_0_0_0,
};
use windows::Win32::System::Variant::VT_BLOB;
use windows::core::{HRESULT, IUnknown, Interface, Ref, implement};

use crate::args::LoopbackMode;
use crate::error::{Context, ProbeError, Result};

/// Activation normally completes in a few milliseconds; this only guards against a hang.
const ACTIVATION_TIMEOUT: Duration = Duration::from_secs(5);

fn loopback_mode(mode: LoopbackMode) -> PROCESS_LOOPBACK_MODE {
    match mode {
        LoopbackMode::Include => PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
        LoopbackMode::Exclude => PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE,
    }
}

fn process_loopback_params(pid: u32, mode: LoopbackMode) -> AUDIOCLIENT_ACTIVATION_PARAMS {
    AUDIOCLIENT_ACTIVATION_PARAMS {
        ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
        Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 {
            ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
                TargetProcessId: pid,
                ProcessLoopbackMode: loopback_mode(mode),
            },
        },
    }
}

/// A `VT_BLOB` `PROPVARIANT` that borrows the activation parameters it points to.
///
/// The lifetime ties the variant to the parameters so they cannot be dropped while Windows may
/// still read them. The variant must never reach `PropVariantClear`: the `windows` crate
/// implements `Drop for PROPVARIANT` with `PropVariantClear`, which would `CoTaskMemFree` the
/// borrowed blob pointer and corrupt the heap. Hence the `ManuallyDrop` wrapper.
struct BorrowedBlobVariant<'a> {
    variant: ManuallyDrop<PROPVARIANT>,
    _params: PhantomData<&'a AUDIOCLIENT_ACTIVATION_PARAMS>,
}

impl<'a> BorrowedBlobVariant<'a> {
    fn new(params: &'a AUDIOCLIENT_ACTIVATION_PARAMS) -> Self {
        let blob = BLOB {
            // The struct is 12 bytes; the cast cannot truncate.
            cbSize: size_of::<AUDIOCLIENT_ACTIVATION_PARAMS>() as u32,
            // Windows only reads the blob; the mutable pointer type is imposed by the C struct.
            pBlobData: std::ptr::from_ref(params).cast::<u8>().cast_mut(),
        };
        let variant = ManuallyDrop::new(PROPVARIANT {
            Anonymous: PROPVARIANT_0 {
                Anonymous: ManuallyDrop::new(PROPVARIANT_0_0 {
                    vt: VT_BLOB,
                    wReserved1: 0,
                    wReserved2: 0,
                    wReserved3: 0,
                    Anonymous: PROPVARIANT_0_0_0 { blob },
                }),
            },
        });
        Self {
            variant,
            _params: PhantomData,
        }
    }

    fn as_ptr(&self) -> *const PROPVARIANT {
        &*self.variant
    }
}

/// Completion callback. `#[implement]` makes it agile (IAgileObject + free-threaded marshaler)
/// by default, as `ActivateAudioInterfaceAsync` requires.
#[implement(IActivateAudioInterfaceCompletionHandler)]
struct ActivationCompletion {
    completed: SyncSender<()>,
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

/// Activates an `IAudioClient` capturing the loopback of `pid`'s process tree.
/// Must be called on a thread with COM initialised (MTA).
pub fn activate_process_loopback(pid: u32, mode: LoopbackMode) -> Result<IAudioClient> {
    let params = process_loopback_params(pid, mode);
    let variant = BorrowedBlobVariant::new(&params);
    let (completed_sender, completed_receiver) = mpsc::sync_channel(1);
    let handler: IActivateAudioInterfaceCompletionHandler = ActivationCompletion {
        completed: completed_sender,
    }
    .into();

    // SAFETY: the path is a static wide string and `handler` is a live COM object (AddRef'd by
    // the callee). `variant` and the `params` it points to stay alive until this function
    // returns, i.e. after completion has been observed; Windows reads them during the call
    // (Microsoft's ApplicationLoopback sample releases them right after it returns).
    let operation = unsafe {
        ActivateAudioInterfaceAsync(
            VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
            &IAudioClient::IID,
            Some(variant.as_ptr()),
            &handler,
        )
    }
    .context("ActivateAudioInterfaceAsync(VAD\\Process_Loopback)")?;

    wait_for_completion(&completed_receiver)?;
    activated_audio_client(&operation)
}

fn wait_for_completion(receiver: &mpsc::Receiver<()>) -> Result<()> {
    match receiver.recv_timeout(ACTIVATION_TIMEOUT) {
        Ok(()) => Ok(()),
        Err(RecvTimeoutError::Timeout) => Err(ProbeError::new(format!(
            "process loopback activation did not complete within {} s",
            ACTIVATION_TIMEOUT.as_secs()
        ))),
        Err(RecvTimeoutError::Disconnected) => Err(ProbeError::new(
            "activation completion handler was released without being called",
        )),
    }
}

fn activated_audio_client(
    operation: &IActivateAudioInterfaceAsyncOperation,
) -> Result<IAudioClient> {
    let mut activation_status = HRESULT(0);
    let mut activated: Option<IUnknown> = None;
    // SAFETY: both out-pointers are valid locals for the duration of the call; the returned
    // interface (if any) is owned by `activated` and released on drop.
    unsafe { operation.GetActivateResult(&mut activation_status, &mut activated) }
        .context("IActivateAudioInterfaceAsyncOperation::GetActivateResult")?;
    activation_status
        .ok()
        .context("process loopback activation failed")?;
    let unknown = activated
        .ok_or_else(|| ProbeError::new("activation succeeded but returned no interface"))?;
    unknown
        .cast::<IAudioClient>()
        .context("QueryInterface(IAudioClient)")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn activation_params_carry_pid_and_mode() {
        let params = process_loopback_params(4321, LoopbackMode::Exclude);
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
    fn blob_variant_points_at_the_params() {
        let params = process_loopback_params(1, LoopbackMode::Include);
        let variant = BorrowedBlobVariant::new(&params);
        // SAFETY: the variant was built with the `VT_BLOB` arm just above.
        let (vt, blob) = unsafe {
            let inner = &variant.variant.Anonymous.Anonymous;
            (inner.vt, inner.Anonymous.blob)
        };
        assert_eq!(vt, VT_BLOB);
        assert_eq!(blob.cbSize, 12);
        assert_eq!(
            blob.pBlobData.cast_const(),
            std::ptr::from_ref(&params).cast::<u8>()
        );
    }
}

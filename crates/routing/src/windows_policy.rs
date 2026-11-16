//! Windows implementation of [`AppRoutePolicy`] over the undocumented
//! `Windows.Media.Internal.AudioPolicyConfig` activation factory.
//!
//! Source of the declarations: EarTrumpet (MIT licence),
//! <https://github.com/File-New-Project/EarTrumpet>, files
//! `EarTrumpet/Interop/MMDeviceAPI/IAudioPolicyConfigFactoryVariantFor21H2.cs`,
//! `IAudioPolicyConfigFactoryVariantForDownlevel.cs`,
//! `EarTrumpet/Interop/Helpers/AudioPolicyConfigFactory.cs` (build selection) and
//! `EarTrumpet/DataModel/WindowsAudio/Internal/AudioPolicyConfigService.cs` (device ID
//! format and the roles it sets). These declarations are written from that description,
//! not copied.
//!
//! Layout, per those files: the factory derives from `IInspectable` and its vtable has
//! 19 methods this module never calls (volume groups, ringer, chat application),
//! followed by `SetPersistedDefaultAudioEndpoint`, `GetPersistedDefaultAudioEndpoint`
//! and `ClearAllPersistedApplicationDefaultEndpoints`. Both variants share that layout;
//! only the interface ID differs (`2a59116d-…` before build 21390, `ab3d4648-…` from
//! 21390). Requesting the wrong ID fails activation with `E_NOINTERFACE`, which turns
//! the feature off instead of calling the wrong slot. Every declared method is
//! exercised by the `#[ignore]` tests in `tests/windows_policy.rs`.

use crate::policy::{
    AppRoutePolicy, PolicyVariant, RouteError, RouteRole, SupportInfo, select_variant,
};
use crate::policy::{pack_render_id, unpack_render_id};
use std::ffi::c_void;
use windows::Wdk::System::SystemServices::RtlGetVersion;
use windows::Win32::Foundation::E_INVALIDARG;
use windows::Win32::Media::Audio::{
    EDataFlow, ERole, eCommunications, eConsole, eMultimedia, eRender,
};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::System::SystemInformation::OSVERSIONINFOW;
use windows::Win32::System::WinRT::RoGetActivationFactory;
use windows::core::{HRESULT, HSTRING, IUnknown, IUnknown_Vtbl};

const ACTIVATABLE_CLASS: &str = "Windows.Media.Internal.AudioPolicyConfig";

/// Declares one factory variant. The factory is an `IInspectable`; its three methods are
/// declared here as placeholders after `IUnknown` (the `interface` macro has no
/// `IInspectable` parent support), which yields the same vtable. The 19 placeholders
/// that follow only place the three routing methods at their positions (vtable slots
/// 25, 26 and 27, counting `IUnknown`'s three from 0). No placeholder is ever called.
macro_rules! audio_policy_config_factory {
    ($name:ident, $iid:literal) => {
        #[windows::core::interface($iid)]
        unsafe trait $name: IUnknown {
            fn inspectable_get_iids(&self) -> HRESULT;
            fn inspectable_get_runtime_class_name(&self) -> HRESULT;
            fn inspectable_get_trust_level(&self) -> HRESULT;
            fn reserved_add_ctx_volume_change(&self) -> HRESULT;
            fn reserved_remove_ctx_volume_changed(&self) -> HRESULT;
            fn reserved_add_ringer_vibrate_state_changed(&self) -> HRESULT;
            fn reserved_remove_ringer_vibrate_state_changed(&self) -> HRESULT;
            fn reserved_set_volume_group_gain_for_id(&self) -> HRESULT;
            fn reserved_get_volume_group_gain_for_id(&self) -> HRESULT;
            fn reserved_get_active_volume_group_for_endpoint_id(&self) -> HRESULT;
            fn reserved_get_volume_groups_for_endpoint(&self) -> HRESULT;
            fn reserved_get_current_volume_context(&self) -> HRESULT;
            fn reserved_set_volume_group_mute_for_id(&self) -> HRESULT;
            fn reserved_get_volume_group_mute_for_id(&self) -> HRESULT;
            fn reserved_set_ringer_vibrate_state(&self) -> HRESULT;
            fn reserved_get_ringer_vibrate_state(&self) -> HRESULT;
            fn reserved_set_preferred_chat_application(&self) -> HRESULT;
            fn reserved_reset_preferred_chat_application(&self) -> HRESULT;
            fn reserved_get_preferred_chat_application(&self) -> HRESULT;
            fn reserved_get_current_chat_applications(&self) -> HRESULT;
            fn reserved_add_chat_context_changed(&self) -> HRESULT;
            fn reserved_remove_chat_context_changed(&self) -> HRESULT;
            /// `device` is an `HSTRING` passed by value; null clears the route.
            fn set_persisted_default_audio_endpoint(
                &self,
                process_id: u32,
                flow: EDataFlow,
                role: ERole,
                device: *mut c_void,
            ) -> HRESULT;
            /// Writes an owned `HSTRING` (possibly empty) to `device`.
            fn get_persisted_default_audio_endpoint(
                &self,
                process_id: u32,
                flow: EDataFlow,
                role: ERole,
                device: *mut HSTRING,
            ) -> HRESULT;
            fn clear_all_persisted_application_default_endpoints(&self) -> HRESULT;
        }
    };
}

audio_policy_config_factory!(
    IAudioPolicyConfigFactoryDownlevel,
    "2a59116d-6c4f-45e0-a74f-707e3fef9258"
);
audio_policy_config_factory!(
    IAudioPolicyConfigFactory21H2,
    "ab3d4648-e242-459f-b02f-541c70306324"
);

enum Factory {
    Downlevel(IAudioPolicyConfigFactoryDownlevel),
    Win21H2(IAudioPolicyConfigFactory21H2),
}

/// Calls the same method on whichever variant was activated. Both traits declare it at
/// the same slot with the same signature, so the body is identical.
macro_rules! dispatch {
    ($factory:expr, $method:ident($($arg:expr),*)) => {
        match $factory {
            Factory::Downlevel(f) => f.$method($($arg),*),
            Factory::Win21H2(f) => f.$method($($arg),*),
        }
    };
}

struct ComGuard;
impl ComGuard {
    fn new() -> Result<Self, String> {
        // SAFETY: called on the routing worker thread and balanced by CoUninitialize in
        // Drop on that same thread (the policy never leaves it).
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }
            .ok()
            .map_err(|e| format!("CoInitializeEx(MTA): {}", hresult(&e)))?;
        Ok(Self)
    }
}
impl Drop for ComGuard {
    fn drop(&mut self) {
        // SAFETY: balances the successful initialization above on the same thread.
        unsafe { CoUninitialize() }
    }
}

/// Created and used only on the [`crate::policy::RouteWorker`] thread.
#[derive(Default)]
pub struct WindowsPolicy {
    // Field order matters: the factory is released before COM is uninitialized.
    factory: Option<(Factory, SupportInfo)>,
    com: Option<ComGuard>,
}

impl WindowsPolicy {
    fn factory(&self) -> Result<&Factory, RouteError> {
        self.factory
            .as_ref()
            .map(|(factory, _)| factory)
            .ok_or_else(|| RouteError::Policy("audio policy factory not activated".into()))
    }

    fn activate(variant: PolicyVariant) -> Result<Factory, String> {
        let class = HSTRING::from(ACTIVATABLE_CLASS);
        // SAFETY: COM is initialized on this thread; the IID passed is the generic
        // type's own, so the returned pointer is of that interface (or the call fails).
        unsafe {
            match variant {
                PolicyVariant::Downlevel => RoGetActivationFactory(&class).map(Factory::Downlevel),
                PolicyVariant::Win21H2 => RoGetActivationFactory(&class).map(Factory::Win21H2),
            }
        }
        .map_err(|e| {
            format!(
                "activate {ACTIVATABLE_CLASS} ({}): {}",
                variant.name(),
                hresult(&e)
            )
        })
    }
}

impl AppRoutePolicy for WindowsPolicy {
    fn probe(&mut self) -> Result<SupportInfo, String> {
        if let Some((_, info)) = &self.factory {
            return Ok(info.clone());
        }
        if self.com.is_none() {
            self.com = Some(ComGuard::new()?);
        }
        let build = windows_build()?;
        let variant = select_variant(build)?;
        let factory = Self::activate(variant)?;
        let info = SupportInfo { build, variant };
        self.factory = Some((factory, info.clone()));
        Ok(info)
    }

    fn get(&mut self, pid: u32, role: RouteRole) -> Result<Option<String>, RouteError> {
        let factory = self.factory()?;
        let mut device = HSTRING::new();
        // SAFETY: slot and signature per the module documentation; `device` is a valid
        // out pointer to an empty HSTRING, and the callee transfers ownership of the
        // string it writes, which `HSTRING`'s Drop releases.
        unsafe {
            dispatch!(
                factory,
                get_persisted_default_audio_endpoint(pid, eRender, erole(role), &mut device)
            )
        }
        .ok()
        .map_err(|e| route_error("GetPersistedDefaultAudioEndpoint", pid, &e))?;
        Ok(unpack_render_id(&device.to_string_lossy()))
    }

    fn set(
        &mut self,
        pid: u32,
        role: RouteRole,
        endpoint_id: Option<&str>,
    ) -> Result<(), RouteError> {
        let factory = self.factory()?;
        let device = endpoint_id.map(|id| HSTRING::from(pack_render_id(id)));
        let raw = device.as_ref().map_or(std::ptr::null_mut(), hstring_abi);
        // SAFETY: slot and signature per the module documentation. `raw` is either null
        // (an empty HSTRING, which clears the route) or borrowed from `device`, which
        // outlives the call; the callee does not take ownership of an input HSTRING.
        unsafe {
            dispatch!(
                factory,
                set_persisted_default_audio_endpoint(pid, eRender, erole(role), raw)
            )
        }
        .ok()
        .map_err(|e| route_error("SetPersistedDefaultAudioEndpoint", pid, &e))
    }

    fn clear_all(&mut self) -> Result<(), String> {
        let factory = self.factory().map_err(|e| e.message().to_owned())?;
        // SAFETY: slot and signature per the module documentation; no arguments.
        unsafe { dispatch!(factory, clear_all_persisted_application_default_endpoints()) }
            .ok()
            .map_err(|e| {
                format!(
                    "ClearAllPersistedApplicationDefaultEndpoints {}",
                    hresult(&e)
                )
            })
    }
}

/// `E_INVALIDARG` is what Windows answers for a process with no audio context (measured
/// on build 26100: every process without an audio stream, and exited ones); it concerns
/// that process only. Anything else means the interface is not working.
fn route_error(call: &str, pid: u32, error: &windows::core::Error) -> RouteError {
    let message = format!("{call}({pid}) {}", hresult(error));
    if error.code() == E_INVALIDARG {
        RouteError::Process(message)
    } else {
        RouteError::Policy(message)
    }
}

fn erole(role: RouteRole) -> ERole {
    match role {
        RouteRole::Console => eConsole,
        RouteRole::Multimedia => eMultimedia,
        RouteRole::Communications => eCommunications,
    }
}

/// The ABI value of a borrowed `HSTRING` (its header pointer).
fn hstring_abi(value: &HSTRING) -> *mut c_void {
    // SAFETY: `HSTRING` is `#[repr(transparent)]` over a single pointer, which is its
    // ABI representation; copying it does not transfer ownership because the original
    // stays alive and is the only one dropped.
    unsafe { std::mem::transmute_copy::<HSTRING, *mut c_void>(value) }
}

/// The real Windows build number (`RtlGetVersion` is not subject to the compatibility
/// shims that make `GetVersionEx` report an older version).
fn windows_build() -> Result<u32, String> {
    let mut info = OSVERSIONINFOW {
        dwOSVersionInfoSize: std::mem::size_of::<OSVERSIONINFOW>() as u32,
        ..Default::default()
    };
    // SAFETY: `info` is a valid, writable OSVERSIONINFOW with its size field set.
    let status = unsafe { RtlGetVersion(&mut info) };
    if status.is_err() {
        return Err(format!("RtlGetVersion: {:#010X}", status.0 as u32));
    }
    Ok(info.dwBuildNumber)
}

/// Public for the real-machine tests, which compare against the Windows build.
pub fn current_windows_build() -> Result<u32, String> {
    windows_build()
}

fn hresult(error: &windows::core::Error) -> String {
    format!("{:#010X}: {}", error.code().0 as u32, error.message())
}

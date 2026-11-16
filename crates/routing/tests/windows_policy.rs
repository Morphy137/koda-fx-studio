//! Real-machine tests of the undocumented `IAudioPolicyConfig` declarations. Together
//! they call every declared method (Get, Set, Clear and ClearAll) on this Windows build.
//!
//! How to run (Windows, from the repository root):
//!
//! ```text
//! cargo test -p fs-routing --test windows_policy -- --ignored --test-threads=1
//! FS_ALLOW_CLEAR_ALL=1 cargo test -p fs-routing --test windows_policy clear_all -- --ignored
//! ```
//!
//! What they change: only the persisted output device of **this test process**
//! (`windows_policy-*.exe`). Windows only routes processes that have an audio context,
//! so each test opens (never starts) a shared-mode stream on the default output first;
//! nothing is played. The original route is restored at the end of each test, even when
//! an assertion fails (a guard restores it on drop). Windows keeps these routes per
//! executable, so a crash before the guard runs leaves a route for the test executable
//! only; "Reset" in Settings > System > Sound > Volume mixer removes it.
//!
//! `clear_all_resets_routes` calls `ClearAllPersistedApplicationDefaultEndpoints`, which
//! resets the routes of every application on the machine (the same as that "Reset"
//! button), so it also requires `FS_ALLOW_CLEAR_ALL=1` and is skipped otherwise.
#![cfg(windows)]

use fs_routing::WindowsPolicy;
use fs_routing::policy::{AppRoutePolicy, RouteError, RouteRole, select_variant};
use windows::Win32::Media::Audio::{
    AUDCLNT_SHAREMODE_SHARED, DEVICE_STATE_ACTIVE, IAudioClient, IMMDeviceEnumerator,
    MMDeviceEnumerator, eConsole, eRender,
};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
};

const ROLES: [RouteRole; 2] = [RouteRole::Console, RouteRole::Multimedia];
/// 100-ns units: a 100 ms shared-mode buffer.
const BUFFER_DURATION: i64 = 1_000_000;

/// An initialized, never started, shared-mode stream: it gives this process an audio
/// context without playing anything. Dropping it releases the stream.
struct AudioContext {
    _client: IAudioClient,
    render_ids: Vec<String>,
}

fn audio_context() -> AudioContext {
    // SAFETY: test thread joins the MTA; COM objects are used only on this thread; the
    // mix format is freed once after Initialize copies it; endpoint IDs are freed once
    // after copying.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).expect("enumerator");
        let device = enumerator
            .GetDefaultAudioEndpoint(eRender, eConsole)
            .expect("default output");
        let client: IAudioClient = device.Activate(CLSCTX_ALL, None).expect("audio client");
        let format = client.GetMixFormat().expect("mix format");
        let initialized = client.Initialize(
            AUDCLNT_SHAREMODE_SHARED,
            0,
            BUFFER_DURATION,
            0,
            format,
            None,
        );
        CoTaskMemFree(Some(format.cast()));
        initialized.expect("initialize shared stream");
        let devices = enumerator
            .EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)
            .expect("enumerate");
        let render_ids = (0..devices.GetCount().expect("count"))
            .map(|i| {
                let raw = devices.Item(i).expect("item").GetId().expect("id");
                let id = raw.to_string().expect("utf16");
                CoTaskMemFree(Some(raw.0.cast()));
                id
            })
            .collect();
        AudioContext {
            _client: client,
            render_ids,
        }
    }
}

/// Restores this process's routes for both routed roles when dropped.
struct Restore {
    policy: WindowsPolicy,
    pid: u32,
    original: Vec<(RouteRole, Option<String>)>,
}
impl Restore {
    fn new(mut policy: WindowsPolicy) -> Self {
        let pid = std::process::id();
        let original = ROLES
            .iter()
            .map(|role| (*role, policy.get(pid, *role).expect("read original route")))
            .collect();
        Self {
            policy,
            pid,
            original,
        }
    }
}
impl Drop for Restore {
    fn drop(&mut self) {
        for (role, id) in &self.original {
            let _ = self.policy.set(self.pid, *role, id.as_deref());
        }
    }
}

fn supported_policy() -> WindowsPolicy {
    let build = fs_routing::current_windows_build().expect("build");
    let mut policy = WindowsPolicy::default();
    let info = policy.probe().expect("supported on this build");
    assert_eq!(info.build, build);
    assert_eq!(Ok(info.variant), select_variant(build));
    eprintln!("Windows build {build}, variant {}", info.variant.name());
    policy
}

#[test]
#[ignore = "real machine: changes and restores this test process's output device"]
fn set_get_and_clear_round_trip_on_this_build() {
    let context = audio_context();
    let mut guard = Restore::new(supported_policy());
    let pid = guard.pid;
    let target = context
        .render_ids
        .iter()
        .find(|id| {
            guard
                .original
                .iter()
                .all(|(_, o)| o.as_deref() != Some(id.as_str()))
        })
        .expect("an active render endpoint different from the current route")
        .clone();

    for role in ROLES {
        guard.policy.set(pid, role, Some(&target)).expect("set");
    }
    for role in ROLES {
        assert_eq!(
            guard.policy.get(pid, role).expect("get"),
            Some(target.clone())
        );
    }
    for role in ROLES {
        guard.policy.set(pid, role, None).expect("clear");
    }
    for role in ROLES {
        assert_eq!(guard.policy.get(pid, role).expect("get"), None);
    }
}

#[test]
#[ignore = "real machine: reads routes of processes without an audio context"]
fn processes_without_audio_are_a_process_error() {
    let mut policy = supported_policy();
    // PIDs are multiples of 4; this one is far above any live process on a desktop.
    let unused_pid = 0x7FFF_FFFC;
    for pid in [unused_pid, std::process::id()] {
        let result = policy.get(pid, RouteRole::Multimedia);
        eprintln!("route of PID {pid} without audio: {result:?}");
        assert!(matches!(result, Err(RouteError::Process(_))), "{result:?}");
    }
    let result = policy.set(unused_pid, RouteRole::Multimedia, None);
    assert!(matches!(result, Err(RouteError::Process(_))), "{result:?}");
}

#[test]
#[ignore = "real machine: resets every application's route; needs FS_ALLOW_CLEAR_ALL=1"]
fn clear_all_resets_routes() {
    if std::env::var("FS_ALLOW_CLEAR_ALL").as_deref() != Ok("1") {
        eprintln!("skipped: set FS_ALLOW_CLEAR_ALL=1 to run");
        return;
    }
    let context = audio_context();
    let mut guard = Restore::new(supported_policy());
    let pid = guard.pid;
    let target = context
        .render_ids
        .first()
        .expect("a render endpoint")
        .clone();
    guard
        .policy
        .set(pid, RouteRole::Multimedia, Some(&target))
        .expect("set");
    guard.policy.clear_all().expect("clear all");
    assert_eq!(
        guard.policy.get(pid, RouteRole::Multimedia).expect("get"),
        None
    );
}

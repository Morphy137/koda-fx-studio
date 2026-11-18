//! Per-application output routing as the UI sees it: whether it is available, where
//! each application plays, which outputs it can be sent to, and the Stream mix option.
//!
//! Pure mapping over facts read elsewhere; the only state is what Windows persists,
//! read back through [`fs_routing::policy::RouteWorker`]. Nothing is stored here.

use crate::AudioDevice;
use fs_audio_engine::DeviceFlow;
use fs_routing::policy::{RouteSupport, SupportInfo};
use serde::Serialize;
use std::collections::HashMap;

/// Render endpoint names of a second VB-Audio cable (VB-Cable A+B), needed by the
/// optional Stream mix. The main `CABLE Input` carries the microphone.
const SECOND_CABLE_PREFIXES: [&str; 2] = ["CABLE-A Input", "CABLE-B Input"];

/// Why an application cannot be routed; the UI shows a translated reason.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NotRoutable {
    /// The Windows "System sounds" session belongs to the audio service.
    SystemSounds,
    /// This application; its microphone and monitoring streams are never rerouted.
    OwnApp,
    /// Windows has no audio context for the process (it exited or stopped playing).
    NoAudioContext,
    /// The feature is unavailable on this machine.
    Unsupported,
    /// Routes are being read for the first time.
    Pending,
}

/// The output of one application session as Windows persists it.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct SessionRoute {
    pub routable: bool,
    /// The application's own output; `None` means it follows the Windows default.
    pub override_id: Option<String>,
    pub override_name: Option<String>,
    pub not_routable: Option<NotRoutable>,
}

/// An output an application can be sent to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RouteTarget {
    pub id: String,
    pub name: String,
    /// A virtual cable: whatever plays there reaches the microphone.
    pub is_virtual: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StreamMixView {
    /// Name of a detected second virtual cable. The mix is not available yet either way.
    pub second_cable: Option<String>,
    pub available: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RoutingView {
    /// `pending`, `supported` or `unsupported`.
    pub status: &'static str,
    pub build: Option<u32>,
    pub variant: Option<&'static str>,
    /// Why routing is unavailable, naming the failed step and its error code.
    pub reason: Option<String>,
    pub targets: Vec<RouteTarget>,
    pub stream_mix: StreamMixView,
}

/// Facts collected by the routing service for one snapshot.
#[derive(Debug, Clone)]
pub struct RouteState {
    pub support: RouteSupport,
    /// Persisted route of each process read on the last refresh.
    pub routes: HashMap<u32, Result<Option<String>, String>>,
    pub own_pid: u32,
}

impl Default for RouteState {
    fn default() -> Self {
        Self {
            support: RouteSupport::Pending,
            routes: HashMap::new(),
            own_pid: std::process::id(),
        }
    }
}

/// Outputs an application can be sent to: every active render endpoint.
pub fn targets(
    devices: &[AudioDevice],
    is_virtual: impl Fn(&AudioDevice) -> bool,
) -> Vec<RouteTarget> {
    devices
        .iter()
        .filter(|d| d.flow == DeviceFlow::Render)
        .map(|d| RouteTarget {
            id: d.id.clone(),
            name: d.name.clone(),
            is_virtual: is_virtual(d),
        })
        .collect()
}

pub fn second_cable(devices: &[AudioDevice]) -> Option<String> {
    devices
        .iter()
        .filter(|d| d.flow == DeviceFlow::Render)
        .find(|d| {
            SECOND_CABLE_PREFIXES.iter().any(|prefix| {
                d.name
                    .get(..prefix.len())
                    .is_some_and(|start| start.eq_ignore_ascii_case(prefix))
            })
        })
        .map(|d| d.name.clone())
}

pub fn routing_view(
    state: &RouteState,
    targets: Vec<RouteTarget>,
    devices: &[AudioDevice],
) -> RoutingView {
    let (status, info, reason) = match &state.support {
        RouteSupport::Pending => ("pending", None, None),
        RouteSupport::Supported(info) => ("supported", Some(info.clone()), None),
        RouteSupport::Unsupported(reason) => ("unsupported", None, Some(reason.clone())),
    };
    let second_cable = second_cable(devices);
    RoutingView {
        status,
        build: info.as_ref().map(|i: &SupportInfo| i.build),
        variant: info.map(|i| i.variant.name()),
        reason,
        targets,
        stream_mix: StreamMixView {
            second_cable,
            available: false,
        },
    }
}

/// Where one session's process plays and whether the user may change it.
pub fn session_route(
    state: &RouteState,
    targets: &[RouteTarget],
    pid: u32,
    system_sounds: bool,
) -> SessionRoute {
    let not_routable = |reason| SessionRoute {
        not_routable: Some(reason),
        ..SessionRoute::default()
    };
    if system_sounds || pid == 0 {
        return not_routable(NotRoutable::SystemSounds);
    }
    if pid == state.own_pid {
        return not_routable(NotRoutable::OwnApp);
    }
    match &state.support {
        RouteSupport::Pending => return not_routable(NotRoutable::Pending),
        RouteSupport::Unsupported(_) => return not_routable(NotRoutable::Unsupported),
        RouteSupport::Supported(_) => {}
    }
    match state.routes.get(&pid) {
        None => not_routable(NotRoutable::Pending),
        Some(Err(_)) => not_routable(NotRoutable::NoAudioContext),
        Some(Ok(override_id)) => SessionRoute {
            routable: true,
            override_name: override_id.as_ref().map(|id| {
                targets
                    .iter()
                    .find(|t| &t.id == id)
                    .map_or_else(|| id.clone(), |t| t.name.clone())
            }),
            override_id: override_id.clone(),
            not_routable: None,
        },
    }
}

/// Names of applications whose own output is a virtual cable (each listed once).
pub fn routed_to_virtual<'a>(
    sessions: impl IntoIterator<Item = (&'a str, &'a SessionRoute)>,
    targets: &[RouteTarget],
) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for (name, route) in sessions {
        let virtual_override = route
            .override_id
            .as_ref()
            .is_some_and(|id| targets.iter().any(|t| &t.id == id && t.is_virtual));
        if virtual_override && !names.iter().any(|n| n == name) {
            names.push(name.to_owned());
        }
    }
    names
}

#[cfg(test)]
mod tests {
    use super::*;
    use fs_audio_engine::DeviceKind;
    use fs_routing::policy::PolicyVariant;

    const OWN: u32 = 100;

    fn render(id: &str, name: &str) -> AudioDevice {
        AudioDevice {
            id: id.into(),
            name: name.into(),
            flow: DeviceFlow::Render,
            is_default: false,
            kind: DeviceKind::Other,
            profile: None,
            output_risk: None,
            usb_key: None,
        }
    }
    fn supported(routes: &[(u32, Result<Option<&str>, &str>)]) -> RouteState {
        RouteState {
            support: RouteSupport::Supported(SupportInfo {
                build: 26_100,
                variant: PolicyVariant::Win21H2,
            }),
            routes: routes
                .iter()
                .map(|(pid, r)| (*pid, r.map(|o| o.map(str::to_owned)).map_err(str::to_owned)))
                .collect(),
            own_pid: OWN,
        }
    }
    fn targets_of(devices: &[AudioDevice]) -> Vec<RouteTarget> {
        targets(devices, |d| d.name.starts_with("CABLE"))
    }

    #[test]
    fn sessions_map_to_their_process_route() {
        let devices = [render("hp", "Headphones"), render("cable", "CABLE Input")];
        let targets = targets_of(&devices);
        let state = supported(&[(1, Ok(None)), (2, Ok(Some("hp"))), (3, Err("E_INVALIDARG"))]);
        let follows = session_route(&state, &targets, 1, false);
        assert!(follows.routable);
        assert_eq!(follows.override_id, None);
        let routed = session_route(&state, &targets, 2, false);
        assert_eq!(routed.override_id.as_deref(), Some("hp"));
        assert_eq!(routed.override_name.as_deref(), Some("Headphones"));
        assert_eq!(
            session_route(&state, &targets, 3, false).not_routable,
            Some(NotRoutable::NoAudioContext)
        );
        assert_eq!(
            session_route(&state, &targets, 4, false).not_routable,
            Some(NotRoutable::Pending)
        );
    }

    #[test]
    fn system_sounds_and_this_app_are_never_routable() {
        let state = supported(&[(OWN, Ok(None)), (0, Ok(None)), (5, Ok(None))]);
        let system = session_route(&state, &[], 5, true);
        assert!(!system.routable);
        assert_eq!(system.not_routable, Some(NotRoutable::SystemSounds));
        assert_eq!(
            session_route(&state, &[], 0, false).not_routable,
            Some(NotRoutable::SystemSounds)
        );
        let own = session_route(&state, &[], OWN, false);
        assert!(!own.routable);
        assert_eq!(own.not_routable, Some(NotRoutable::OwnApp));
    }

    #[test]
    fn unsupported_routing_disables_every_session_and_says_why() {
        let state = RouteState {
            support: RouteSupport::Unsupported("activate: 0x80004002".into()),
            ..supported(&[(1, Ok(None))])
        };
        assert_eq!(
            session_route(&state, &[], 1, false).not_routable,
            Some(NotRoutable::Unsupported)
        );
        let view = routing_view(&state, vec![], &[]);
        assert_eq!(view.status, "unsupported");
        assert_eq!(view.reason.as_deref(), Some("activate: 0x80004002"));
        assert_eq!(view.build, None);
    }

    #[test]
    fn supported_view_reports_build_and_variant() {
        let view = routing_view(&supported(&[]), vec![], &[]);
        assert_eq!(view.status, "supported");
        assert_eq!(view.build, Some(26_100));
        assert_eq!(view.variant, Some("21h2"));
    }

    #[test]
    fn targets_are_render_endpoints_with_virtual_flag() {
        let mut capture = render("mic", "Microphone");
        capture.flow = DeviceFlow::Capture;
        let devices = [
            render("hp", "Headphones"),
            render("cable", "CABLE Input"),
            capture,
        ];
        let targets = targets_of(&devices);
        assert_eq!(targets.len(), 2);
        assert!(!targets[0].is_virtual);
        assert!(targets[1].is_virtual);
    }

    #[test]
    fn stream_mix_needs_a_second_cable_and_is_never_available_yet() {
        let one = [render("cable", "CABLE Input (VB-Audio Virtual Cable)")];
        let view = routing_view(&supported(&[]), vec![], &one);
        assert_eq!(view.stream_mix.second_cable, None);
        assert!(!view.stream_mix.available);
        let two = [
            render("cable", "CABLE Input (VB-Audio Virtual Cable)"),
            render("a", "CABLE-A Input (VB-Audio Cable A)"),
        ];
        let view = routing_view(&supported(&[]), vec![], &two);
        assert_eq!(
            view.stream_mix.second_cable.as_deref(),
            Some("CABLE-A Input (VB-Audio Cable A)")
        );
        assert!(!view.stream_mix.available);
    }

    #[test]
    fn apps_routed_to_a_virtual_cable_are_named_once() {
        let devices = [render("hp", "Headphones"), render("cable", "CABLE Input")];
        let targets = targets_of(&devices);
        let state = supported(&[(1, Ok(Some("cable"))), (2, Ok(Some("hp"))), (3, Ok(None))]);
        let routes: Vec<_> = [(1, "Spotify"), (1, "Spotify"), (2, "Chrome"), (3, "Game")]
            .iter()
            .map(|(pid, name)| (*name, session_route(&state, &targets, *pid, false)))
            .collect();
        let names = routed_to_virtual(routes.iter().map(|(n, r)| (*n, r)), &targets);
        assert_eq!(names, vec!["Spotify".to_owned()]);
    }
}

//! Device planning (pure logic): which endpoints a session should use right now, and whether a
//! running session still uses them.
//!
//! The plan is recomputed from a fresh device list on every start attempt and every device
//! notification. An automatic choice therefore follows the Windows default capture endpoint,
//! wherever it moves (for example when a microphone is unplugged or plugged back in). A saved
//! device id waits for exactly that device.

use crate::config::EngineConfig;
use crate::devices::{
    DeviceFlow, DeviceInfo, default_cable_device, default_capture_device, default_monitor_device,
    find_device,
};
use crate::error::{EngineError, Result};
use crate::status::MonitorUnavailableReason;

/// The capture endpoint the configuration asks for, if it is present.
pub fn resolve_capture<'a>(
    config: &EngineConfig,
    devices: &'a [DeviceInfo],
) -> Result<&'a DeviceInfo> {
    match &config.capture_device_id {
        Some(id) => find_device(devices, DeviceFlow::Capture, id)
            .ok_or_else(|| EngineError::DeviceNotFound(id.clone())),
        None => default_capture_device(devices).ok_or(EngineError::NoCaptureDevice),
    }
}

/// The cable endpoint the configuration asks for, if it is present.
pub fn resolve_cable<'a>(
    config: &EngineConfig,
    devices: &'a [DeviceInfo],
) -> Result<&'a DeviceInfo> {
    match &config.cable_device_id {
        Some(id) => find_device(devices, DeviceFlow::Render, id)
            .ok_or_else(|| EngineError::DeviceNotFound(id.clone())),
        None => default_cable_device(devices).ok_or(EngineError::NoCableDevice),
    }
}

/// The monitor endpoint, or why there is none. Never the cable itself.
fn resolve_monitor_endpoint<'a>(
    config: &EngineConfig,
    devices: &'a [DeviceInfo],
    cable: Option<&DeviceInfo>,
) -> std::result::Result<&'a DeviceInfo, MonitorUnavailableReason> {
    let candidate = match &config.monitor_device_id {
        Some(id) => find_device(devices, DeviceFlow::Render, id),
        None => default_monitor_device(devices),
    };
    let device = candidate.ok_or(MonitorUnavailableReason::NoDevice)?;
    if cable.is_some_and(|cable| cable.id == device.id) {
        return Err(MonitorUnavailableReason::IsCable);
    }
    Ok(device)
}

/// Endpoint ids a running session uses (`None` when that path is not running).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RunningDevices {
    pub capture: Option<String>,
    pub cable: Option<String>,
    pub monitor: Option<String>,
}

/// What a device change means for the running session.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DeviceDelta {
    /// The capture or cable endpoint to use differs from the running one: restart the session.
    pub voice_stale: bool,
    /// The monitor endpoint to use differs from the running one: restart the monitor only.
    pub monitor_stale: bool,
}

/// The endpoints a session should use, or what is missing.
#[derive(Debug)]
pub struct DevicePlan {
    pub capture: Result<DeviceInfo>,
    pub cable: Result<DeviceInfo>,
    pub monitor: std::result::Result<DeviceInfo, MonitorUnavailableReason>,
}

/// The two endpoints of the voice path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VoiceTargets {
    pub capture: DeviceInfo,
    pub cable: DeviceInfo,
}

/// Resolves the configuration against the devices that are present right now.
pub fn plan_devices(config: &EngineConfig, devices: &[DeviceInfo]) -> DevicePlan {
    let capture = resolve_capture(config, devices).cloned();
    let cable = resolve_cable(config, devices).cloned();
    let monitor = resolve_monitor_endpoint(config, devices, cable.as_ref().ok()).cloned();
    DevicePlan {
        capture,
        cable,
        monitor,
    }
}

impl DevicePlan {
    /// The voice endpoints, or the error describing the first missing one.
    pub fn voice_targets(self) -> Result<VoiceTargets> {
        Ok(VoiceTargets {
            capture: self.capture?,
            cable: self.cable?,
        })
    }

    /// Compares the plan with the endpoints a session is running on.
    ///
    /// A device that is absent from the plan is not "stale": a vanished device ends its own
    /// stream with an error, and the recovery path takes it from there.
    pub fn delta(&self, running: &RunningDevices) -> DeviceDelta {
        let differs = |planned: &Result<DeviceInfo>, running: &Option<String>| {
            planned
                .as_ref()
                .is_ok_and(|device| running.as_deref() != Some(device.id.as_str()))
        };
        let planned_monitor = self.monitor.as_ref().ok().map(|device| device.id.as_str());
        DeviceDelta {
            voice_stale: differs(&self.capture, &running.capture)
                || differs(&self.cable, &running.cable),
            monitor_stale: planned_monitor != running.monitor.as_deref(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::devices::DeviceKind;
    use crate::devices::test_support::{device, owner_machine, without};

    fn running(capture: &str, cable: &str, monitor: Option<&str>) -> RunningDevices {
        RunningDevices {
            capture: Some(capture.to_owned()),
            cable: Some(cable.to_owned()),
            monitor: monitor.map(str::to_owned),
        }
    }

    #[test]
    fn automatic_choice_matches_the_owner_machine() {
        let plan = plan_devices(&EngineConfig::default(), &owner_machine());
        assert_eq!(plan.capture.unwrap().id, "cap-mic");
        assert_eq!(plan.cable.unwrap().id, "ren-cable");
        assert_eq!(plan.monitor.unwrap().id, "ren-head");
    }

    #[test]
    fn automatic_capture_follows_the_windows_default_when_a_microphone_is_unplugged_and_back() {
        let config = EngineConfig::default();
        let unplugged = without(owner_machine(), "cap-mic");
        assert_eq!(
            plan_devices(&config, &unplugged).capture.unwrap().id,
            "cap-web"
        );
        let plan = plan_devices(&config, &owner_machine());
        assert_eq!(plan.capture.as_ref().unwrap().id, "cap-mic");
        assert_eq!(plan.capture.unwrap().kind, DeviceKind::Microphone);
    }

    #[test]
    fn the_default_microphone_reappearing_makes_a_session_on_the_fallback_stale() {
        let config = EngineConfig::default();
        let plan = plan_devices(&config, &owner_machine());
        let delta = plan.delta(&running("cap-web", "ren-cable", Some("ren-head")));
        assert!(delta.voice_stale);
        assert!(!delta.monitor_stale);
    }

    #[test]
    fn the_automatic_choice_is_not_a_preferred_brand() {
        let mut devices = owner_machine();
        for entry in &mut devices {
            entry.is_default = entry.id == "cap-web";
        }
        let plan = plan_devices(&EngineConfig::default(), &devices);
        assert_eq!(plan.capture.unwrap().id, "cap-web");
    }

    #[test]
    fn a_session_on_the_planned_devices_is_not_stale() {
        let plan = plan_devices(&EngineConfig::default(), &owner_machine());
        let delta = plan.delta(&running("cap-mic", "ren-cable", Some("ren-head")));
        assert_eq!(delta, DeviceDelta::default());
    }

    #[test]
    fn an_explicit_device_that_is_absent_is_reported_as_not_found() {
        let config = EngineConfig {
            capture_device_id: Some("cap-gone".to_owned()),
            ..EngineConfig::default()
        };
        let plan = plan_devices(&config, &owner_machine());
        assert!(matches!(plan.capture, Err(EngineError::DeviceNotFound(id)) if id == "cap-gone"));
        // The rest of the plan is unaffected.
        assert!(plan.cable.is_ok());
    }

    #[test]
    fn a_saved_device_is_kept_even_when_another_microphone_is_the_default() {
        let config = EngineConfig {
            capture_device_id: Some("cap-web".to_owned()),
            ..EngineConfig::default()
        };
        let plan = plan_devices(&config, &owner_machine());
        assert_eq!(plan.capture.as_ref().unwrap().id, "cap-web");
        let delta = plan.delta(&running("cap-web", "ren-cable", Some("ren-head")));
        assert!(!delta.voice_stale);
    }

    #[test]
    fn an_absent_planned_device_is_not_stale() {
        let unplugged = without(owner_machine(), "cap-mic");
        let config = EngineConfig {
            capture_device_id: Some("cap-mic".to_owned()),
            ..EngineConfig::default()
        };
        let plan = plan_devices(&config, &unplugged);
        assert!(plan.capture.is_err());
        let delta = plan.delta(&running("cap-mic", "ren-cable", Some("ren-head")));
        assert!(!delta.voice_stale);
    }

    #[test]
    fn missing_monitor_devices_are_reported_without_touching_the_voice_plan() {
        let no_headphones = without(owner_machine(), "ren-head");
        let plan = plan_devices(&EngineConfig::default(), &no_headphones);
        assert!(plan.capture.is_ok() && plan.cable.is_ok());
        assert_eq!(
            plan.monitor.unwrap_err(),
            MonitorUnavailableReason::NoDevice
        );
    }

    #[test]
    fn the_monitor_moves_to_the_new_default_render_endpoint() {
        let mut devices = owner_machine();
        devices.push(device("ren-usb", "USB Headset", DeviceFlow::Render, false));
        for entry in &mut devices {
            if entry.flow == DeviceFlow::Render {
                entry.is_default = entry.id == "ren-usb";
            }
        }
        let plan = plan_devices(&EngineConfig::default(), &devices);
        assert_eq!(plan.monitor.as_ref().unwrap().id, "ren-usb");
        let delta = plan.delta(&running("cap-mic", "ren-cable", Some("ren-head")));
        assert!(delta.monitor_stale);
        assert!(!delta.voice_stale);
    }

    #[test]
    fn the_cable_is_never_the_monitor() {
        let mut devices = owner_machine();
        for entry in &mut devices {
            if entry.flow == DeviceFlow::Render {
                entry.is_default = entry.id == "ren-cable";
            }
        }
        let plan = plan_devices(&EngineConfig::default(), &devices);
        assert_eq!(plan.monitor.unwrap_err(), MonitorUnavailableReason::IsCable);
    }

    #[test]
    fn a_vanished_monitor_makes_a_running_monitor_stale() {
        let no_headphones = without(owner_machine(), "ren-head");
        let plan = plan_devices(&EngineConfig::default(), &no_headphones);
        let delta = plan.delta(&running("cap-mic", "ren-cable", Some("ren-head")));
        assert!(delta.monitor_stale);
        // Nothing running and nothing planned: nothing to do.
        let idle = plan.delta(&running("cap-mic", "ren-cable", None));
        assert!(!idle.monitor_stale);
    }

    #[test]
    fn voice_targets_report_the_first_missing_endpoint() {
        let plan = plan_devices(&EngineConfig::default(), &[]);
        assert!(matches!(
            plan.voice_targets(),
            Err(EngineError::NoCaptureDevice)
        ));
        let only_mic = vec![device("c", "Mic", DeviceFlow::Capture, true)];
        let plan = plan_devices(&EngineConfig::default(), &only_mic);
        assert!(matches!(
            plan.voice_targets(),
            Err(EngineError::NoCableDevice)
        ));
    }
}

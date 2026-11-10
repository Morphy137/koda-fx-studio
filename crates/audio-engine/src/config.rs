//! Engine configuration, its validation and the resolution of automatic device choices.

use crate::devices::{
    DeviceFlow, DeviceInfo, default_cable_device, default_capture_device, default_monitor_device,
    find_device,
};
use crate::error::{EngineError, Result};

/// Lowest accepted monitor gain.
pub const MIN_MONITOR_GAIN_DB: f32 = -60.0;
/// Highest accepted monitor gain.
pub const MAX_MONITOR_GAIN_DB: f32 = 12.0;
/// Decibels per decade for amplitude ratios.
const DECIBELS_PER_AMPLITUDE_DECADE: f32 = 20.0;

/// What the caller wants to run. `None` ids mean automatic choice.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct EngineConfig {
    pub capture_device_id: Option<String>,
    pub cable_device_id: Option<String>,
    pub monitor_device_id: Option<String>,
    pub monitor_enabled: bool,
    pub monitor_gain_db: f32,
}

/// Clamps a monitor gain to the accepted range; NaN becomes the minimum.
pub fn clamp_monitor_gain_db(gain_db: f32) -> f32 {
    if gain_db.is_nan() {
        return MIN_MONITOR_GAIN_DB;
    }
    gain_db.clamp(MIN_MONITOR_GAIN_DB, MAX_MONITOR_GAIN_DB)
}

/// Linear amplitude gain for a decibel value.
pub fn db_to_linear(gain_db: f32) -> f32 {
    10f32.powf(gain_db / DECIBELS_PER_AMPLITUDE_DECADE)
}

impl EngineConfig {
    /// Rejects configurations that can never work, before any device is touched.
    pub fn validate(&self) -> Result<()> {
        if !self.monitor_gain_db.is_finite() {
            return Err(EngineError::InvalidConfig(
                "monitor_gain_db must be a finite number".to_owned(),
            ));
        }
        if let (Some(cable), Some(monitor)) = (&self.cable_device_id, &self.monitor_device_id)
            && cable == monitor
        {
            return Err(EngineError::MonitorIsCable);
        }
        Ok(())
    }
}

/// The endpoints the engine will open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedDevices {
    pub capture: DeviceInfo,
    pub cable: DeviceInfo,
    /// `None` when there is no usable monitor endpoint and monitoring is off.
    pub monitor: Option<DeviceInfo>,
}

/// Turns the configuration plus the active devices into concrete endpoints.
pub fn resolve_devices(config: &EngineConfig, devices: &[DeviceInfo]) -> Result<ResolvedDevices> {
    config.validate()?;

    let capture = match &config.capture_device_id {
        Some(id) => find_device(devices, DeviceFlow::Capture, id)
            .ok_or_else(|| EngineError::DeviceNotFound(id.clone()))?,
        None => default_capture_device(devices).ok_or(EngineError::NoCaptureDevice)?,
    };
    let cable = match &config.cable_device_id {
        Some(id) => find_device(devices, DeviceFlow::Render, id)
            .ok_or_else(|| EngineError::DeviceNotFound(id.clone()))?,
        None => default_cable_device(devices).ok_or(EngineError::NoCableDevice)?,
    };
    let monitor = resolve_monitor(config, devices, cable)?;

    Ok(ResolvedDevices {
        capture: capture.clone(),
        cable: cable.clone(),
        monitor: monitor.cloned(),
    })
}

fn resolve_monitor<'a>(
    config: &EngineConfig,
    devices: &'a [DeviceInfo],
    cable: &DeviceInfo,
) -> Result<Option<&'a DeviceInfo>> {
    if let Some(id) = &config.monitor_device_id {
        let device = find_device(devices, DeviceFlow::Render, id)
            .ok_or_else(|| EngineError::DeviceNotFound(id.clone()))?;
        if device.id == cable.id {
            return Err(EngineError::MonitorIsCable);
        }
        return Ok(Some(device));
    }
    // Automatic choice: the default render endpoint, unless that is the cable itself.
    match default_monitor_device(devices) {
        Some(device) if device.id == cable.id => {
            if config.monitor_enabled {
                Err(EngineError::MonitorIsCable)
            } else {
                Ok(None)
            }
        }
        Some(device) => Ok(Some(device)),
        None if config.monitor_enabled => Err(EngineError::NoMonitorDevice),
        None => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::devices::test_support::{device, owner_machine};

    #[test]
    fn automatic_choice_matches_the_owner_machine() {
        let resolved = resolve_devices(&EngineConfig::default(), &owner_machine()).unwrap();
        assert_eq!(resolved.capture.id, "cap-mic");
        assert_eq!(resolved.cable.id, "ren-cable");
        assert_eq!(resolved.monitor.unwrap().id, "ren-head");
    }

    #[test]
    fn explicit_ids_win_over_automatic_choice() {
        let config = EngineConfig {
            capture_device_id: Some("cap-web".to_owned()),
            monitor_device_id: Some("ren-cable16".to_owned()),
            ..EngineConfig::default()
        };
        let resolved = resolve_devices(&config, &owner_machine()).unwrap();
        assert_eq!(resolved.capture.id, "cap-web");
        assert_eq!(resolved.monitor.unwrap().id, "ren-cable16");
    }

    #[test]
    fn explicit_monitor_equal_to_cable_is_refused() {
        let config = EngineConfig {
            cable_device_id: Some("ren-cable".to_owned()),
            monitor_device_id: Some("ren-cable".to_owned()),
            ..EngineConfig::default()
        };
        assert!(matches!(
            config.validate(),
            Err(EngineError::MonitorIsCable)
        ));
    }

    #[test]
    fn monitor_resolved_to_the_cable_is_refused() {
        let config = EngineConfig {
            monitor_device_id: Some("ren-cable".to_owned()),
            ..EngineConfig::default()
        };
        assert!(matches!(
            resolve_devices(&config, &owner_machine()),
            Err(EngineError::MonitorIsCable)
        ));
    }

    #[test]
    fn default_render_being_the_cable_disables_monitoring_unless_requested() {
        let mut devices = owner_machine();
        for entry in &mut devices {
            entry.is_default = entry.id == "ren-cable" || entry.flow == DeviceFlow::Capture;
        }
        let off = resolve_devices(&EngineConfig::default(), &devices).unwrap();
        assert!(off.monitor.is_none());
        let on = EngineConfig {
            monitor_enabled: true,
            ..EngineConfig::default()
        };
        assert!(matches!(
            resolve_devices(&on, &devices),
            Err(EngineError::MonitorIsCable)
        ));
    }

    #[test]
    fn missing_devices_are_reported() {
        let no_cable = vec![device("c", "Mic", DeviceFlow::Capture, true)];
        assert!(matches!(
            resolve_devices(&EngineConfig::default(), &no_cable),
            Err(EngineError::NoCableDevice)
        ));
        assert!(matches!(
            resolve_devices(&EngineConfig::default(), &[]),
            Err(EngineError::NoCaptureDevice)
        ));
        let config = EngineConfig {
            capture_device_id: Some("nope".to_owned()),
            ..EngineConfig::default()
        };
        assert!(matches!(
            resolve_devices(&config, &owner_machine()),
            Err(EngineError::DeviceNotFound(_))
        ));
    }

    #[test]
    fn no_render_device_with_monitor_enabled_is_an_error() {
        let devices = vec![
            device("c", "Mic", DeviceFlow::Capture, true),
            device("k", "CABLE Input", DeviceFlow::Render, false),
        ];
        let config = EngineConfig {
            monitor_enabled: true,
            ..EngineConfig::default()
        };
        assert!(matches!(
            resolve_devices(&config, &devices),
            Err(EngineError::NoMonitorDevice)
        ));
        assert!(
            resolve_devices(&EngineConfig::default(), &devices)
                .unwrap()
                .monitor
                .is_none()
        );
    }

    #[test]
    fn non_finite_gain_is_invalid() {
        let config = EngineConfig {
            monitor_gain_db: f32::NAN,
            ..EngineConfig::default()
        };
        assert!(matches!(
            config.validate(),
            Err(EngineError::InvalidConfig(_))
        ));
    }

    #[test]
    fn gain_is_clamped_and_converted() {
        assert_eq!(clamp_monitor_gain_db(100.0), MAX_MONITOR_GAIN_DB);
        assert_eq!(clamp_monitor_gain_db(-100.0), MIN_MONITOR_GAIN_DB);
        assert_eq!(clamp_monitor_gain_db(f32::NAN), MIN_MONITOR_GAIN_DB);
        assert!((db_to_linear(0.0) - 1.0).abs() < 1e-6);
        assert!((db_to_linear(-20.0) - 0.1).abs() < 1e-6);
    }
}

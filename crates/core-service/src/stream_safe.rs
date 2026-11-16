//! Pure Stream Safe policy and session-only stream-mode state.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CableMode {
    Exclusive,
    Shared,
    Unknown,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    Info,
    Warning,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    RetryExclusive,
    UsePhysicalOutput,
    DisableVoiceMonitor,
    DisableSoundboardMonitor,
    DisableListen,
    InspectListen,
    InspectCable,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Finding {
    pub code: &'static str,
    pub severity: Severity,
    pub action: Action,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Inputs {
    pub cable_mode: CableMode,
    pub communications_virtual: bool,
    pub default_output_virtual: bool,
    pub voice_monitor: bool,
    pub soundboard_monitor: bool,
    pub listen: Option<bool>,
}

/// Evaluates one observation; callers must provide actual observed values.
pub fn evaluate(inputs: Inputs) -> Vec<Finding> {
    let mut result = Vec::new();
    let mut add = |condition, code, severity, action| {
        if condition {
            result.push(Finding {
                code,
                severity,
                action,
            });
        }
    };
    add(
        inputs.cable_mode == CableMode::Shared,
        "stream_safe.cable_shared",
        Severity::Warning,
        Action::RetryExclusive,
    );
    add(
        inputs.cable_mode == CableMode::Unknown,
        "stream_safe.cable_unknown",
        Severity::Warning,
        Action::InspectCable,
    );
    add(
        inputs.communications_virtual,
        "stream_safe.communications_virtual",
        Severity::Warning,
        Action::UsePhysicalOutput,
    );
    add(
        inputs.default_output_virtual,
        "stream_safe.default_output_virtual",
        Severity::Warning,
        Action::UsePhysicalOutput,
    );
    add(
        inputs.voice_monitor,
        "stream_safe.voice_monitor",
        Severity::Info,
        Action::DisableVoiceMonitor,
    );
    add(
        inputs.soundboard_monitor,
        "stream_safe.soundboard_monitor",
        Severity::Info,
        Action::DisableSoundboardMonitor,
    );
    add(
        inputs.listen == Some(true),
        "stream_safe.listen_enabled",
        Severity::Warning,
        Action::DisableListen,
    );
    add(
        inputs.listen.is_none(),
        "stream_safe.listen_unknown",
        Severity::Info,
        Action::InspectListen,
    );
    result
}

/// The two monitor-enable settings only; gains and all other settings are untouched.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Monitoring {
    pub voice: bool,
    pub soundboard: bool,
}
/// Session-only overlay: save/persist `intended()`, apply `effective()` to the engine.
/// Route every user edit through `set_intended`, including edits made while active.
/// Such edits remain muted until exit, and the latest intent is restored on exit.
/// Repeated activation/deactivation is idempotent. Never persist `effective()` while active.
/// The integration layer must synchronize external edits and apply the returned effective state.
#[derive(Debug)]
pub struct StreamMode {
    intended: Monitoring,
    active: bool,
}
impl StreamMode {
    pub fn new(intended: Monitoring) -> Self {
        Self {
            intended,
            active: false,
        }
    }
    pub fn set_active(&mut self, active: bool) {
        self.active = active;
    }
    pub fn set_intended(&mut self, intended: Monitoring) {
        self.intended = intended;
    }
    pub fn intended(&self) -> Monitoring {
        self.intended
    }
    pub fn effective(&self) -> Monitoring {
        if self.active {
            Monitoring {
                voice: false,
                soundboard: false,
            }
        } else {
            self.intended
        }
    }
    pub fn is_active(&self) -> bool {
        self.active
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn safe_inputs() -> Inputs {
        Inputs {
            cable_mode: CableMode::Exclusive,
            communications_virtual: false,
            default_output_virtual: false,
            voice_monitor: false,
            soundboard_monitor: false,
            listen: Some(false),
        }
    }
    #[test]
    fn unknown_listen_is_informational_not_a_warning() {
        let findings = evaluate(Inputs {
            listen: None,
            ..safe_inputs()
        });
        assert_eq!(
            findings,
            [Finding {
                code: "stream_safe.listen_unknown",
                severity: Severity::Info,
                action: Action::InspectListen
            }]
        );
    }
    #[test]
    fn known_safe_state_has_no_findings() {
        assert!(evaluate(safe_inputs()).is_empty());
    }
    #[test]
    fn unedited_monitoring_restores_all_combinations() {
        for voice in [false, true] {
            for soundboard in [false, true] {
                let original = Monitoring { voice, soundboard };
                let mut mode = StreamMode::new(original);
                assert!(!mode.is_active());
                mode.set_active(true);
                assert!(mode.is_active());
                assert_eq!(mode.intended(), original);
                mode.set_active(false);
                assert_eq!(mode.effective(), original);
            }
        }
    }

    #[test]
    fn shared_cable_warns_with_action() {
        assert_eq!(
            evaluate(Inputs {
                cable_mode: CableMode::Shared,
                ..safe_inputs()
            }),
            vec![Finding {
                code: "stream_safe.cable_shared",
                severity: Severity::Warning,
                action: Action::RetryExclusive
            }]
        );
    }
    #[test]
    fn reports_all_other_risks_and_unknown_listen() {
        let found = evaluate(Inputs {
            communications_virtual: true,
            default_output_virtual: true,
            voice_monitor: true,
            soundboard_monitor: true,
            listen: None,
            ..safe_inputs()
        });
        let codes: Vec<_> = found.iter().map(|f| f.code).collect();
        assert_eq!(
            codes,
            [
                "stream_safe.communications_virtual",
                "stream_safe.default_output_virtual",
                "stream_safe.voice_monitor",
                "stream_safe.soundboard_monitor",
                "stream_safe.listen_unknown"
            ]
        );
    }

    #[test]
    fn stream_mode_suppresses_edits_and_restores_latest_intent() {
        let original = Monitoring {
            voice: true,
            soundboard: false,
        };
        let mut mode = StreamMode::new(original);
        mode.set_active(true);
        assert_eq!(
            mode.effective(),
            Monitoring {
                voice: false,
                soundboard: false
            }
        );
        assert_eq!(mode.intended(), original);
        let edited = Monitoring {
            voice: false,
            soundboard: true,
        };
        mode.set_intended(edited);
        assert_eq!(
            mode.effective(),
            Monitoring {
                voice: false,
                soundboard: false
            }
        );
        assert_eq!(mode.intended(), edited);
        mode.set_active(true);
        mode.set_active(false);
        assert_eq!(mode.effective(), edited);
    }

    #[test]
    fn unknown_cable_and_enabled_listen_cannot_be_reported_safe() {
        let findings = evaluate(Inputs {
            cable_mode: CableMode::Unknown,
            listen: Some(true),
            ..safe_inputs()
        });
        assert_eq!(
            findings,
            [
                Finding {
                    code: "stream_safe.cable_unknown",
                    severity: Severity::Warning,
                    action: Action::InspectCable
                },
                Finding {
                    code: "stream_safe.listen_enabled",
                    severity: Severity::Warning,
                    action: Action::DisableListen
                }
            ]
        );
    }
}

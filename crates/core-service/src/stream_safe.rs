//! Pure Stream Safe policy and session-only stream-mode state.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CableMode {
    Exclusive,
    Shared,
    Unknown,
}
/// `Problem`: the stream can carry audio it should not. `Warning`: a check could not
/// be completed or a setting is degraded. `Info`: worth knowing, never a leak.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    Info,
    Warning,
    Problem,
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
    InspectOutput,
    /// Nothing the user can change; the finding only reports what failed.
    None,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Finding {
    pub code: &'static str,
    pub severity: Severity,
    pub action: Action,
}
/// One observation. `None` means the check itself failed (the caller reports why);
/// it is never a stand-in for "not virtual".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Inputs {
    pub cable_mode: CableMode,
    /// Windows default output (console role) is a virtual cable.
    pub default_output_virtual: Option<bool>,
    /// Windows default communications output is a virtual cable.
    pub communications_output_virtual: Option<bool>,
    /// A communication app (Discord or user-marked) plays to a virtual cable.
    pub communications_app_virtual: bool,
    /// Every active render endpoint and session was read.
    pub sessions_complete: bool,
    /// An application's own output (per-app routing) is a virtual cable.
    pub app_routed_virtual: bool,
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
        Severity::Problem,
        Action::RetryExclusive,
    );
    add(
        inputs.cable_mode == CableMode::Unknown,
        "stream_safe.cable_unknown",
        Severity::Warning,
        Action::InspectCable,
    );
    add(
        inputs.default_output_virtual == Some(true),
        "stream_safe.default_output_virtual",
        Severity::Problem,
        Action::UsePhysicalOutput,
    );
    add(
        inputs.default_output_virtual.is_none(),
        "stream_safe.default_output_unknown",
        Severity::Warning,
        Action::InspectOutput,
    );
    add(
        inputs.communications_output_virtual == Some(true),
        "stream_safe.communications_virtual",
        Severity::Problem,
        Action::UsePhysicalOutput,
    );
    add(
        inputs.communications_output_virtual.is_none(),
        "stream_safe.communications_unknown",
        Severity::Warning,
        Action::InspectOutput,
    );
    add(
        inputs.communications_app_virtual,
        "stream_safe.communications_app_virtual",
        Severity::Problem,
        Action::UsePhysicalOutput,
    );
    // Deliberate for some (music for the call), so a warning: the app plays into the
    // microphone. The per-app device picker undoes it.
    add(
        inputs.app_routed_virtual,
        "stream_safe.app_routed_virtual",
        Severity::Warning,
        Action::None,
    );
    add(
        !inputs.sessions_complete,
        "stream_safe.sessions_incomplete",
        Severity::Warning,
        Action::None,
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
        Severity::Problem,
        Action::DisableListen,
    );
    // Listen lives in an undocumented endpoint property that is read-only here (see
    // `fs_routing`). It is unknown only when that read failed, so a note, never a warning.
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
            default_output_virtual: Some(false),
            communications_output_virtual: Some(false),
            communications_app_virtual: false,
            sessions_complete: true,
            app_routed_virtual: false,
            voice_monitor: false,
            soundboard_monitor: false,
            listen: Some(false),
        }
    }
    #[test]
    fn an_app_routed_to_a_cable_is_a_warning() {
        let findings = evaluate(Inputs {
            app_routed_virtual: true,
            ..safe_inputs()
        });
        assert_eq!(
            findings,
            [Finding {
                code: "stream_safe.app_routed_virtual",
                severity: Severity::Warning,
                action: Action::None,
            }]
        );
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
    fn enabled_listen_is_a_problem_that_opens_windows_settings() {
        assert_eq!(
            evaluate(Inputs {
                listen: Some(true),
                ..safe_inputs()
            }),
            [Finding {
                code: "stream_safe.listen_enabled",
                severity: Severity::Problem,
                action: Action::DisableListen
            }]
        );
    }
    #[test]
    fn known_safe_state_has_no_findings() {
        assert!(evaluate(safe_inputs()).is_empty());
    }
    #[test]
    fn failed_role_lookups_are_unknown_warnings_with_inspect_action() {
        let findings = evaluate(Inputs {
            default_output_virtual: None,
            communications_output_virtual: None,
            ..safe_inputs()
        });
        assert_eq!(
            findings,
            [
                Finding {
                    code: "stream_safe.default_output_unknown",
                    severity: Severity::Warning,
                    action: Action::InspectOutput
                },
                Finding {
                    code: "stream_safe.communications_unknown",
                    severity: Severity::Warning,
                    action: Action::InspectOutput
                }
            ]
        );
    }
    #[test]
    fn incomplete_enumeration_is_a_warning_without_action() {
        assert_eq!(
            evaluate(Inputs {
                sessions_complete: false,
                ..safe_inputs()
            }),
            [Finding {
                code: "stream_safe.sessions_incomplete",
                severity: Severity::Warning,
                action: Action::None
            }]
        );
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
    fn shared_cable_is_a_problem_with_action() {
        assert_eq!(
            evaluate(Inputs {
                cable_mode: CableMode::Shared,
                ..safe_inputs()
            }),
            vec![Finding {
                code: "stream_safe.cable_shared",
                severity: Severity::Problem,
                action: Action::RetryExclusive
            }]
        );
    }
    #[test]
    fn reports_all_other_risks_and_unknown_listen() {
        let found = evaluate(Inputs {
            communications_output_virtual: Some(true),
            communications_app_virtual: true,
            default_output_virtual: Some(true),
            voice_monitor: true,
            soundboard_monitor: true,
            listen: None,
            ..safe_inputs()
        });
        let codes: Vec<_> = found.iter().map(|f| (f.code, f.severity)).collect();
        assert_eq!(
            codes,
            [
                ("stream_safe.default_output_virtual", Severity::Problem),
                ("stream_safe.communications_virtual", Severity::Problem),
                ("stream_safe.communications_app_virtual", Severity::Problem),
                ("stream_safe.voice_monitor", Severity::Info),
                ("stream_safe.soundboard_monitor", Severity::Info),
                ("stream_safe.listen_unknown", Severity::Info)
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
                    severity: Severity::Problem,
                    action: Action::DisableListen
                }
            ]
        );
    }
}

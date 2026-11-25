//! Pure communications-session classification.

const EXECUTABLES_KEY: &str = "communications_executables";
/// Preference keys owned by the backend: the frontend's own preferences never overwrite them.
const BACKEND_KEYS: [&str; 3] = [
    EXECUTABLES_KEY,
    crate::app_profiles::APP_PROFILES_KEY,
    crate::first_run::FIRST_RUN_KEY,
];

impl crate::AudioService {
    /// Returns the user-marked executable basenames; Discord is always detected separately.
    pub fn communications_executables(&self) -> Vec<String> {
        self.ui_prefs()
            .get(EXECUTABLES_KEY)
            .and_then(|v| v.as_array())
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_str().map(str::to_owned))
            .collect()
    }

    /// Replaces frontend-owned preferences while retaining the backend-owned keys (the marked
    /// list and the per-app profiles).
    pub fn set_frontend_ui_prefs(
        &mut self,
        mut prefs: serde_json::Value,
    ) -> Result<(), crate::ServiceError> {
        if let Some(map) = prefs.as_object_mut() {
            let current = self.ui_prefs();
            for key in BACKEND_KEYS {
                map.remove(key);
                if let Some(existing) = current.get(key) {
                    map.insert(key.into(), existing.clone());
                }
            }
        }
        self.set_ui_prefs(prefs)
    }

    /// Updates only the marked list and schedules the usual preferences save.
    pub fn set_communications_executables(
        &mut self,
        executables: Vec<String>,
    ) -> Result<(), crate::ServiceError> {
        let mut prefs = self.ui_prefs();
        prefs[EXECUTABLES_KEY] = serde_json::json!(executables);
        self.set_ui_prefs(prefs)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EndpointClass {
    Virtual,
    Physical,
    Unknown,
}

#[derive(Debug, Clone, Copy)]
pub struct SessionDescriptor<'a> {
    pub executable: Option<&'a str>,
    pub active: bool,
    pub endpoint: EndpointClass,
}

/// Evaluates only active sessions. Executables and user selections are matched by
/// exact ASCII-case-insensitive basename (both Windows and slash paths supported).
///
/// `Some(true)` means a matching session is observed on a virtual endpoint;
/// `Some(false)` requires a complete inventory with no possible match. `None`
/// means an incomplete inventory or an active session whose unknown executable
/// or endpoint could conceal a match. A positive observation wins over unknowns.
/// The caller must classify endpoints conservatively; unknown is not physical.
pub fn communications_virtual(
    sessions: &[SessionDescriptor<'_>],
    user_executables: &[String],
    sessions_complete: bool,
) -> Option<bool> {
    let mut uncertain = !sessions_complete;
    for session in sessions.iter().filter(|session| session.active) {
        if session.endpoint == EndpointClass::Physical {
            continue;
        }
        let name = session.executable.and_then(|executable| {
            executable
                .rsplit(['/', '\\'])
                .next()
                .filter(|name| !name.is_empty())
        });
        let Some(name) = name else {
            uncertain = true;
            continue;
        };
        let matches = name.eq_ignore_ascii_case("discord.exe")
            || user_executables.iter().any(|selected| {
                let selected_name = selected.rsplit(['/', '\\']).next().unwrap_or("");
                !selected_name.is_empty() && name.eq_ignore_ascii_case(selected_name)
            });
        if matches {
            if session.endpoint == EndpointClass::Virtual {
                return Some(true);
            }
            uncertain = true;
        }
    }
    if uncertain { None } else { Some(false) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn incomplete_inventory_is_unknown_unless_positive_is_observed() {
        assert_eq!(communications_virtual(&[], &[], false), None);
        let sessions = [SessionDescriptor {
            executable: Some("discord.exe"),
            active: true,
            endpoint: EndpointClass::Virtual,
        }];
        assert_eq!(communications_virtual(&sessions, &[], false), Some(true));
    }

    #[test]
    fn inactive_and_unmatched_sessions_do_not_trigger_detection() {
        let sessions = [
            SessionDescriptor {
                executable: Some("discord.exe"),
                active: false,
                endpoint: EndpointClass::Virtual,
            },
            SessionDescriptor {
                executable: Some("not-discord.exe"),
                active: true,
                endpoint: EndpointClass::Unknown,
            },
            SessionDescriptor {
                executable: Some("discord.exe.bak"),
                active: true,
                endpoint: EndpointClass::Virtual,
            },
        ];
        assert_eq!(
            communications_virtual(&sessions, &["".into()], true),
            Some(false)
        );
    }

    #[test]
    fn matched_app_on_unknown_endpoint_is_unknown() {
        let sessions = [SessionDescriptor {
            executable: Some("discord.exe"),
            active: true,
            endpoint: EndpointClass::Unknown,
        }];
        assert_eq!(communications_virtual(&sessions, &[], true), None);
    }

    #[test]
    fn missing_executable_on_virtual_endpoint_is_unknown() {
        let sessions = [SessionDescriptor {
            executable: None,
            active: true,
            endpoint: EndpointClass::Virtual,
        }];
        assert_eq!(communications_virtual(&sessions, &[], true), None);
    }

    #[test]
    fn complete_inventory_without_virtual_match_is_false() {
        let sessions = [SessionDescriptor {
            executable: Some("discord.exe"),
            active: true,
            endpoint: EndpointClass::Physical,
        }];
        assert_eq!(communications_virtual(&sessions, &[], true), Some(false));
    }

    #[test]
    fn user_selected_basename_matches_case_insensitively() {
        let sessions = [SessionDescriptor {
            executable: Some(r"C:\Apps\TEAMS.exe"),
            active: true,
            endpoint: EndpointClass::Virtual,
        }];
        assert_eq!(
            communications_virtual(&sessions, &["teams.EXE".into()], true),
            Some(true)
        );
    }

    #[test]
    fn active_discord_on_virtual_endpoint_is_detected() {
        let sessions = [SessionDescriptor {
            executable: Some(r"C:\Users\example\Discord.EXE"),
            active: true,
            endpoint: EndpointClass::Virtual,
        }];
        assert_eq!(communications_virtual(&sessions, &[], true), Some(true));
    }
}

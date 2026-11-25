//! How the application behaves around its window: what it does at launch and when the window is
//! closed. Persisted in `settings.json` under `behavior`.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The persisted behaviour switches.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BehaviorSettings {
    /// Start the audio engine as soon as the application launches.
    pub start_engine_on_launch: bool,
    /// With `start_engine_on_launch`: leave the engine off at launch when the user had stopped it
    /// before the application last closed.
    pub resume_engine_state: bool,
    /// Register the application to start with Windows (launched hidden in the tray).
    pub launch_at_login: bool,
    /// Closing the window hides it to the tray instead of quitting.
    pub close_to_tray: bool,
    /// Launch with the window hidden in the tray.
    pub start_minimized: bool,
    /// Silence the soundboard on the virtual microphone while the mic is muted (the software
    /// mute or the microphone's own). Off: the soundboard keeps playing.
    pub silence_soundboard_when_muted: bool,
}

impl Default for BehaviorSettings {
    fn default() -> Self {
        Self {
            start_engine_on_launch: true,
            resume_engine_state: true,
            launch_at_login: false,
            close_to_tray: true,
            start_minimized: false,
            silence_soundboard_when_muted: false,
        }
    }
}

/// A partial update of [`BehaviorSettings`]: omitted fields keep their value.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct BehaviorPatch {
    pub start_engine_on_launch: Option<bool>,
    pub resume_engine_state: Option<bool>,
    pub launch_at_login: Option<bool>,
    pub close_to_tray: Option<bool>,
    pub start_minimized: Option<bool>,
    pub silence_soundboard_when_muted: Option<bool>,
}

impl BehaviorSettings {
    /// The settings in `value`, field by field: anything missing or of the wrong type keeps its
    /// default.
    pub(crate) fn from_value_lenient(value: Option<&Value>) -> Self {
        let defaults = Self::default();
        let Some(Value::Object(map)) = value else {
            return defaults;
        };
        let flag =
            |key: &str, fallback: bool| map.get(key).and_then(Value::as_bool).unwrap_or(fallback);
        Self {
            start_engine_on_launch: flag("start_engine_on_launch", defaults.start_engine_on_launch),
            resume_engine_state: flag("resume_engine_state", defaults.resume_engine_state),
            launch_at_login: flag("launch_at_login", defaults.launch_at_login),
            close_to_tray: flag("close_to_tray", defaults.close_to_tray),
            start_minimized: flag("start_minimized", defaults.start_minimized),
            silence_soundboard_when_muted: flag(
                "silence_soundboard_when_muted",
                defaults.silence_soundboard_when_muted,
            ),
        }
    }

    /// These settings with `patch` applied.
    pub fn patched(self, patch: BehaviorPatch) -> Self {
        Self {
            start_engine_on_launch: patch
                .start_engine_on_launch
                .unwrap_or(self.start_engine_on_launch),
            resume_engine_state: patch
                .resume_engine_state
                .unwrap_or(self.resume_engine_state),
            launch_at_login: patch.launch_at_login.unwrap_or(self.launch_at_login),
            close_to_tray: patch.close_to_tray.unwrap_or(self.close_to_tray),
            start_minimized: patch.start_minimized.unwrap_or(self.start_minimized),
            silence_soundboard_when_muted: patch
                .silence_soundboard_when_muted
                .unwrap_or(self.silence_soundboard_when_muted),
        }
    }

    /// Whether the engine should start at launch, given whether it was running when the
    /// application last closed (`None` when that is unknown).
    pub fn should_start_engine(&self, last_engine_running: Option<bool>) -> bool {
        self.start_engine_on_launch
            && !(self.resume_engine_state && last_engine_running == Some(false))
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn defaults_start_the_engine_and_close_to_the_tray() {
        let defaults = BehaviorSettings::default();
        assert!(defaults.start_engine_on_launch);
        assert!(defaults.close_to_tray);
        assert!(!defaults.start_minimized);
        assert!(defaults.resume_engine_state);
        assert!(!defaults.launch_at_login, "starting with Windows is opt-in");
    }

    #[test]
    fn the_engine_resumes_as_the_user_left_it() {
        let defaults = BehaviorSettings::default();
        assert!(defaults.should_start_engine(None), "first run");
        assert!(defaults.should_start_engine(Some(true)));
        assert!(!defaults.should_start_engine(Some(false)));
        let always = defaults.patched(BehaviorPatch {
            resume_engine_state: Some(false),
            ..BehaviorPatch::default()
        });
        assert!(always.should_start_engine(Some(false)));
        let never = defaults.patched(BehaviorPatch {
            start_engine_on_launch: Some(false),
            ..BehaviorPatch::default()
        });
        assert!(!never.should_start_engine(None));
        assert!(!never.should_start_engine(Some(true)));
    }

    #[test]
    fn the_soundboard_keeps_playing_while_muted_by_default_and_the_choice_persists() {
        assert!(!BehaviorSettings::default().silence_soundboard_when_muted);
        // A file written before the option existed gets the default.
        let old = json!({ "start_minimized": true });
        assert!(!BehaviorSettings::from_value_lenient(Some(&old)).silence_soundboard_when_muted);
        let on = BehaviorSettings::default().patched(BehaviorPatch {
            silence_soundboard_when_muted: Some(true),
            ..BehaviorPatch::default()
        });
        let round_trip: Value = serde_json::to_value(on).unwrap();
        assert!(
            BehaviorSettings::from_value_lenient(Some(&round_trip)).silence_soundboard_when_muted
        );
    }

    #[test]
    fn lenient_parsing_keeps_valid_fields_and_defaults_the_rest() {
        let value = json!({
            "start_engine_on_launch": false,
            "close_to_tray": "yes",
            "unknown": 1
        });
        let parsed = BehaviorSettings::from_value_lenient(Some(&value));
        assert!(!parsed.start_engine_on_launch);
        assert!(parsed.close_to_tray, "a wrongly typed field is defaulted");
        assert!(!parsed.start_minimized);
        assert_eq!(
            BehaviorSettings::from_value_lenient(Some(&json!([1]))),
            BehaviorSettings::default()
        );
        assert_eq!(
            BehaviorSettings::from_value_lenient(None),
            BehaviorSettings::default()
        );
    }

    #[test]
    fn a_patch_changes_only_the_fields_it_names() {
        let patched = BehaviorSettings::default().patched(BehaviorPatch {
            start_minimized: Some(true),
            ..BehaviorPatch::default()
        });
        assert!(patched.start_minimized);
        assert!(patched.close_to_tray);
        assert!(patched.start_engine_on_launch);
        let patch: BehaviorPatch =
            serde_json::from_value(json!({ "close_to_tray": false })).unwrap();
        assert_eq!(patch.close_to_tray, Some(false));
        assert_eq!(patch.start_minimized, None);
    }
}

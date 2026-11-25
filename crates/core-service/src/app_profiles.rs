//! Per-app profiles: switch the voice preset (and optionally the voice character) while a given
//! program runs or has the foreground window, and put things back when it goes away.
//!
//! Semantics:
//! - Rules are evaluated in list order; the first enabled rule whose process matches wins.
//! - The first switch remembers the preset and character that were active; when no rule matches
//!   any more, that state is restored. Moving from one rule to another keeps the original state.
//! - A manual preset or character change while a rule is active is respected: the switcher stops
//!   acting for that rule and does not restore anything when its process exits. Once the process
//!   exits (or the rule stops matching) and starts again, the rule applies again.
//!
//! The rules are persisted inside the preferences object under a backend-owned key, next to the
//! marked communications apps. Matching and switching are pure; process probing lives in
//! `fs-routing` and is called from [`probe_processes`] off the audio thread.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{AudioService, ParamValues, ServiceError};

/// Key of the rules inside the preferences object.
pub(crate) const APP_PROFILES_KEY: &str = "app_profiles";
/// Most rules kept; more is a mistake, not a use case.
pub const MAX_APP_PROFILE_RULES: usize = 64;
/// Longest accepted executable name (Windows `MAX_PATH`).
const MAX_PROCESS_NAME_CHARS: usize = 260;
/// Longest accepted rule id.
const MAX_RULE_ID_CHARS: usize = 64;

/// When a rule's process counts as present.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProfileTrigger {
    /// The process is running, in the foreground or not.
    #[default]
    Running,
    /// The process owns the foreground window.
    Foreground,
}

/// One rule: while `process` is present, use `preset` (and `character` when set).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppProfileRule {
    pub id: String,
    /// Executable file name, `VALORANT.exe`; matched case-insensitively, `.exe` optional.
    pub process: String,
    pub preset: String,
    #[serde(default)]
    pub character: Option<String>,
    #[serde(default = "enabled_by_default")]
    pub enabled: bool,
    #[serde(default)]
    pub trigger: ProfileTrigger,
}

fn enabled_by_default() -> bool {
    true
}

/// The feature switch and the rules, highest priority first.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppProfilesConfig {
    /// Off by default: nothing switches until the user turns the feature on.
    pub enabled: bool,
    pub rules: Vec<AppProfileRule>,
}

impl AppProfilesConfig {
    /// The configuration stored in `value`; a malformed one reads as the default and malformed
    /// rules are dropped.
    pub(crate) fn from_value_lenient(value: Option<&Value>) -> Self {
        let Some(Value::Object(map)) = value else {
            return Self::default();
        };
        let enabled = map.get("enabled").and_then(Value::as_bool).unwrap_or(false);
        let rules = map
            .get("rules")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|rule| serde_json::from_value(rule.clone()).ok())
            .collect();
        Self { enabled, rules }.sanitized()
    }

    /// A copy that is valid: names trimmed to their file name, rules without a process, preset or
    /// id dropped, ids unique, at most [`MAX_APP_PROFILE_RULES`] rules.
    pub fn sanitized(&self) -> Self {
        let mut seen = HashSet::new();
        let rules = self
            .rules
            .iter()
            .filter_map(|rule| {
                let process = file_name(&rule.process).to_owned();
                let id = rule.id.trim().to_owned();
                let preset = rule.preset.trim().to_owned();
                let valid = !process_key(&process).is_empty()
                    && process.chars().count() <= MAX_PROCESS_NAME_CHARS
                    && !id.is_empty()
                    && id.chars().count() <= MAX_RULE_ID_CHARS
                    && !preset.is_empty();
                (valid && seen.insert(id.clone())).then(|| AppProfileRule {
                    id,
                    process,
                    preset,
                    character: rule
                        .character
                        .as_deref()
                        .map(str::trim)
                        .filter(|character| !character.is_empty())
                        .map(str::to_owned),
                    ..rule.clone()
                })
            })
            .take(MAX_APP_PROFILE_RULES)
            .collect();
        Self {
            enabled: self.enabled,
            rules,
        }
    }
}

/// The file name of a path, trimmed.
fn file_name(value: &str) -> &str {
    value.trim().rsplit(['/', '\\']).next().unwrap_or("").trim()
}

/// The comparable form of an executable name: file name, lower case, without `.exe`.
pub fn process_key(name: &str) -> String {
    let lower = file_name(name).to_ascii_lowercase();
    match lower.strip_suffix(".exe") {
        Some(stem) => stem.to_owned(),
        None => lower,
    }
}

/// Which programs run and which one is in front, as [`process_key`]s.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProcessObservation {
    pub running: HashSet<String>,
    pub foreground: Option<String>,
}

impl ProcessObservation {
    /// An observation from raw executable names.
    pub fn from_names<'a>(
        running: impl IntoIterator<Item = &'a str>,
        foreground: Option<&str>,
    ) -> Self {
        Self {
            running: running.into_iter().map(process_key).collect(),
            foreground: foreground.map(process_key),
        }
    }

    fn matches(&self, rule: &AppProfileRule) -> bool {
        let key = process_key(&rule.process);
        match rule.trigger {
            ProfileTrigger::Running => self.running.contains(&key),
            ProfileTrigger::Foreground => self.foreground.as_deref() == Some(key.as_str()),
        }
    }
}

/// The highest-priority enabled rule whose process is present; `None` when the feature is off.
pub fn matching_rule<'a>(
    config: &'a AppProfilesConfig,
    observation: &ProcessObservation,
) -> Option<&'a AppProfileRule> {
    if !config.enabled {
        return None;
    }
    config
        .rules
        .iter()
        .find(|rule| rule.enabled && observation.matches(rule))
}

/// The preset and character the user has now.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct VoiceState {
    pub preset: Option<String>,
    pub character: Option<String>,
}

/// What the switcher wants done. Apply the preset first, then the character.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProfileAction {
    /// Switch to a rule's voice; `character` is `None` when it stays as it is.
    Apply {
        preset: String,
        character: Option<String>,
    },
    /// Put back what was active before the first switch; `None` parts stay as they are.
    Restore {
        preset: Option<String>,
        character: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ActiveProfile {
    rule_id: String,
    applied_preset: String,
    /// The character the switcher set, `None` when it left the character alone.
    applied_character: Option<String>,
    /// The state before the first switch.
    restore: VoiceState,
    /// Whether some rule in this run changed the character (it is then restored too).
    touched_character: bool,
    /// The user changed the preset or character by hand: hands off until the rule stops matching.
    overridden: bool,
}

/// The profile in effect, for the UI indicator.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ActiveProfileStatus {
    pub rule_id: String,
    pub process: String,
    pub preset: String,
    pub character: Option<String>,
    /// The user changed the voice by hand while the rule is active.
    pub overridden: bool,
}

/// Decides when to switch and when to restore. Pure: feed it observations, carry out its
/// actions.
#[derive(Debug, Clone, Default)]
pub struct ProfileSwitcher {
    active: Option<ActiveProfile>,
}

impl ProfileSwitcher {
    /// One decision for the current processes and voice.
    pub fn step(
        &mut self,
        config: &AppProfilesConfig,
        observation: &ProcessObservation,
        current: &VoiceState,
    ) -> Option<ProfileAction> {
        if let Some(active) = &mut self.active {
            let preset_moved = current.preset.as_deref() != Some(active.applied_preset.as_str());
            let character_moved =
                active.applied_character.is_some() && current.character != active.applied_character;
            if preset_moved || character_moved {
                active.overridden = true;
            }
        }
        let matched = matching_rule(config, observation);
        match (self.active.take(), matched) {
            (None, None) => None,
            (None, Some(rule)) => Some(self.switch_to(rule, current.clone(), false, current)),
            (Some(active), None) => {
                if active.overridden {
                    return None;
                }
                Some(ProfileAction::Restore {
                    preset: active.restore.preset,
                    character: active
                        .restore
                        .character
                        .filter(|_| active.touched_character),
                })
            }
            (Some(active), Some(rule)) if active.rule_id == rule.id => {
                let up_to_date = active.applied_preset == rule.preset
                    && (rule.character.is_none() || active.applied_character == rule.character);
                if active.overridden || up_to_date {
                    self.active = Some(active);
                    return None;
                }
                // The rule was edited while active.
                Some(self.switch_to(rule, active.restore, active.touched_character, current))
            }
            (Some(active), Some(rule)) => {
                if active.overridden {
                    // The user's own choice becomes what is restored after the new rule.
                    Some(self.switch_to(rule, current.clone(), false, current))
                } else {
                    Some(self.switch_to(rule, active.restore, active.touched_character, current))
                }
            }
        }
    }

    fn switch_to(
        &mut self,
        rule: &AppProfileRule,
        restore: VoiceState,
        touched_character: bool,
        current: &VoiceState,
    ) -> ProfileAction {
        // A rule without a character puts back the original one if an earlier rule changed it.
        let character = rule.character.clone().or_else(|| {
            touched_character
                .then(|| restore.character.clone())
                .flatten()
        });
        let touched_character = touched_character || rule.character.is_some();
        let applied_character = character.clone().or_else(|| {
            // Left alone: track what is there so a manual change is still noticed.
            touched_character
                .then(|| current.character.clone())
                .flatten()
        });
        self.active = Some(ActiveProfile {
            rule_id: rule.id.clone(),
            applied_preset: rule.preset.clone(),
            applied_character,
            restore,
            touched_character,
            overridden: false,
        });
        ProfileAction::Apply {
            preset: rule.preset.clone(),
            character,
        }
    }

    /// The last action could not be carried out (a preset that no longer exists): stop acting
    /// until the rule stops matching, and restore nothing.
    pub fn mark_failed(&mut self) {
        if let Some(active) = &mut self.active {
            active.overridden = true;
        }
    }

    /// The profile in effect, if any.
    pub fn status(&self, config: &AppProfilesConfig) -> Option<ActiveProfileStatus> {
        let active = self.active.as_ref()?;
        let process = config
            .rules
            .iter()
            .find(|rule| rule.id == active.rule_id)
            .map(|rule| rule.process.clone())
            .unwrap_or_default();
        Some(ActiveProfileStatus {
            rule_id: active.rule_id.clone(),
            process,
            preset: active.applied_preset.clone(),
            character: active.applied_character.clone(),
            overridden: active.overridden,
        })
    }
}

/// The switcher and its last reported status, kept by the caller next to the service.
#[derive(Debug, Default)]
pub struct AppProfilesRuntime {
    switcher: ProfileSwitcher,
    last_status: Option<ActiveProfileStatus>,
}

/// What one [`AppProfilesRuntime::tick`] changed.
#[derive(Debug, Default)]
pub struct TickOutcome {
    /// The status changed since the previous tick; `status` is the new one.
    pub status_changed: bool,
    pub status: Option<ActiveProfileStatus>,
    /// The chain values after a switch, for the UI.
    pub values: Option<ParamValues>,
}

impl AppProfilesRuntime {
    /// Runs one decision against the service and carries it out.
    pub fn tick(
        &mut self,
        service: &mut AudioService,
        observation: &ProcessObservation,
    ) -> TickOutcome {
        let config = service.app_profiles();
        let settings = service.settings();
        let current = VoiceState {
            preset: settings.preset,
            character: settings.character,
        };
        let values = match self.switcher.step(&config, observation, &current) {
            None => None,
            Some(action) => match carry_out(service, &action) {
                Ok(values) => Some(values),
                Err(_) => {
                    self.switcher.mark_failed();
                    None
                }
            },
        };
        let status = self.switcher.status(&config);
        let status_changed = status != self.last_status;
        self.last_status = status.clone();
        TickOutcome {
            status_changed,
            status,
            values,
        }
    }

    /// The profile in effect after the last tick.
    pub fn status(&self) -> Option<ActiveProfileStatus> {
        self.last_status.clone()
    }
}

fn carry_out(
    service: &mut AudioService,
    action: &ProfileAction,
) -> Result<ParamValues, ServiceError> {
    let (preset, character) = match action {
        ProfileAction::Apply { preset, character } => (Some(preset), character.as_ref()),
        ProfileAction::Restore { preset, character } => (preset.as_ref(), character.as_ref()),
    };
    let mut values = None;
    if let Some(preset) = preset {
        values = Some(service.apply_preset(preset)?);
    }
    if let Some(character) = character {
        values = Some(service.apply_character(character)?);
    }
    Ok(values.unwrap_or_else(|| service.param_values()))
}

/// Reads the running programs and the foreground one. Costs a process snapshot; call it off the
/// audio thread, about once a second.
pub fn probe_processes() -> ProcessObservation {
    #[cfg(windows)]
    {
        let processes = fs_routing::running_processes().unwrap_or_default();
        let foreground = fs_routing::foreground_pid().and_then(|pid| {
            processes
                .iter()
                .find(|process| process.pid == pid)
                .map(|process| process.name.as_str())
        });
        ProcessObservation::from_names(
            processes.iter().map(|process| process.name.as_str()),
            foreground,
        )
    }
    #[cfg(not(windows))]
    {
        ProcessObservation::default()
    }
}

/// Executable names of the programs that show a window, sorted and without duplicates or this
/// application: what the rule editor offers to pick from.
pub fn running_apps() -> Vec<String> {
    #[cfg(windows)]
    {
        let windowed = fs_routing::windowed_pids();
        let own = std::process::id();
        let mut names: Vec<String> = fs_routing::running_processes()
            .unwrap_or_default()
            .into_iter()
            .filter(|process| process.pid != own && windowed.contains(&process.pid))
            .map(|process| process.name)
            .collect();
        names.sort_by_key(|name| name.to_ascii_lowercase());
        names.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
        names
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

impl AudioService {
    /// The per-app profile rules and the feature switch.
    pub fn app_profiles(&self) -> AppProfilesConfig {
        AppProfilesConfig::from_value_lenient(self.ui_prefs().get(APP_PROFILES_KEY))
    }

    /// Replaces the rules (sanitized) and schedules the usual preferences save.
    pub fn set_app_profiles(
        &mut self,
        config: AppProfilesConfig,
    ) -> Result<AppProfilesConfig, ServiceError> {
        let config = config.sanitized();
        let mut prefs = self.ui_prefs();
        prefs[APP_PROFILES_KEY] =
            serde_json::to_value(&config).map_err(|error| ServiceError::SettingsIo {
                action: "store the app profiles",
                reason: error.to_string(),
            })?;
        self.set_ui_prefs(prefs)?;
        Ok(config)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn rule(id: &str, process: &str, preset: &str) -> AppProfileRule {
        AppProfileRule {
            id: id.to_owned(),
            process: process.to_owned(),
            preset: preset.to_owned(),
            character: None,
            enabled: true,
            trigger: ProfileTrigger::Running,
        }
    }

    fn config(rules: Vec<AppProfileRule>) -> AppProfilesConfig {
        AppProfilesConfig {
            enabled: true,
            rules,
        }
    }

    fn running(names: &[&str]) -> ProcessObservation {
        ProcessObservation::from_names(names.iter().copied(), None)
    }

    fn voice(preset: &str, character: &str) -> VoiceState {
        VoiceState {
            preset: Some(preset.to_owned()),
            character: Some(character.to_owned()),
        }
    }

    fn apply(preset: &str, character: Option<&str>) -> Option<ProfileAction> {
        Some(ProfileAction::Apply {
            preset: preset.to_owned(),
            character: character.map(str::to_owned),
        })
    }

    fn restore(preset: Option<&str>, character: Option<&str>) -> Option<ProfileAction> {
        Some(ProfileAction::Restore {
            preset: preset.map(str::to_owned),
            character: character.map(str::to_owned),
        })
    }

    #[test]
    fn process_names_match_case_insensitively_with_or_without_extension_or_path() {
        assert_eq!(process_key("VALORANT.exe"), "valorant");
        assert_eq!(process_key("valorant"), "valorant");
        assert_eq!(process_key(r"C:\Games\Riot\VALORANT.EXE"), "valorant");
        assert_eq!(process_key("  notepad.exe "), "notepad");
        let observation = running(&["Notepad.EXE"]);
        let rules = config(vec![rule("a", "notepad", "radio")]);
        assert_eq!(matching_rule(&rules, &observation).unwrap().id, "a");
    }

    #[test]
    fn nothing_matches_while_the_feature_is_off_or_the_rule_is_disabled() {
        let observation = running(&["notepad.exe"]);
        let mut rules = config(vec![rule("a", "notepad.exe", "radio")]);
        rules.enabled = false;
        assert!(matching_rule(&rules, &observation).is_none());
        rules.enabled = true;
        rules.rules[0].enabled = false;
        assert!(matching_rule(&rules, &observation).is_none());
    }

    #[test]
    fn the_first_matching_rule_in_list_order_wins() {
        let rules = config(vec![
            rule("game", "VALORANT.exe", "broadcast"),
            rule("editor", "notepad.exe", "radio"),
        ]);
        let both = running(&["notepad.exe", "VALORANT.exe"]);
        assert_eq!(matching_rule(&rules, &both).unwrap().id, "game");
        let editor = running(&["notepad.exe"]);
        assert_eq!(matching_rule(&rules, &editor).unwrap().id, "editor");
    }

    #[test]
    fn a_foreground_rule_needs_the_window_in_front() {
        let mut foreground = rule("a", "notepad.exe", "radio");
        foreground.trigger = ProfileTrigger::Foreground;
        let rules = config(vec![foreground]);
        let behind = ProcessObservation::from_names(["notepad.exe"], Some("explorer.exe"));
        assert!(matching_rule(&rules, &behind).is_none());
        let in_front = ProcessObservation::from_names(["notepad.exe"], Some("NOTEPAD.EXE"));
        assert!(matching_rule(&rules, &in_front).is_some());
    }

    #[test]
    fn switches_when_the_process_starts_and_restores_when_it_exits() {
        let rules = config(vec![rule("a", "notepad.exe", "radio")]);
        let mut switcher = ProfileSwitcher::default();
        let before = voice("natural", "none");
        assert_eq!(switcher.step(&rules, &running(&[]), &before), None);
        assert_eq!(
            switcher.step(&rules, &running(&["notepad.exe"]), &before),
            apply("radio", None)
        );
        let during = voice("radio", "none");
        assert_eq!(
            switcher.step(&rules, &running(&["notepad.exe"]), &during),
            None
        );
        assert_eq!(
            switcher.status(&rules).unwrap().process,
            "notepad.exe",
            "the indicator names the process"
        );
        // The character was never touched, so only the preset comes back.
        assert_eq!(
            switcher.step(&rules, &running(&[]), &during),
            restore(Some("natural"), None)
        );
        assert!(switcher.status(&rules).is_none());
    }

    #[test]
    fn a_rule_with_a_character_restores_the_character_too() {
        let mut with_character = rule("a", "notepad.exe", "radio");
        with_character.character = Some("robot".to_owned());
        let rules = config(vec![with_character]);
        let mut switcher = ProfileSwitcher::default();
        assert_eq!(
            switcher.step(
                &rules,
                &running(&["notepad.exe"]),
                &voice("natural", "none")
            ),
            apply("radio", Some("robot"))
        );
        assert_eq!(
            switcher.step(&rules, &running(&[]), &voice("radio", "robot")),
            restore(Some("natural"), Some("none"))
        );
    }

    #[test]
    fn a_manual_change_is_respected_until_the_process_exits_and_starts_again() {
        let rules = config(vec![rule("a", "notepad.exe", "radio")]);
        let mut switcher = ProfileSwitcher::default();
        let open = running(&["notepad.exe"]);
        switcher.step(&rules, &open, &voice("natural", "none"));
        // The user picks another preset while notepad runs: no fight.
        let manual = voice("broadcast", "none");
        assert_eq!(switcher.step(&rules, &open, &manual), None);
        assert_eq!(switcher.step(&rules, &open, &manual), None);
        assert!(switcher.status(&rules).unwrap().overridden);
        // Exit: the manual choice stays.
        assert_eq!(switcher.step(&rules, &running(&[]), &manual), None);
        // Re-entry: the rule applies again and remembers the manual choice.
        assert_eq!(switcher.step(&rules, &open, &manual), apply("radio", None));
        assert_eq!(
            switcher.step(&rules, &running(&[]), &voice("radio", "none")),
            restore(Some("broadcast"), None)
        );
    }

    #[test]
    fn a_manual_character_change_counts_when_the_rule_set_the_character() {
        let mut with_character = rule("a", "notepad.exe", "radio");
        with_character.character = Some("robot".to_owned());
        let rules = config(vec![with_character]);
        let mut switcher = ProfileSwitcher::default();
        let open = running(&["notepad.exe"]);
        switcher.step(&rules, &open, &voice("natural", "none"));
        assert_eq!(switcher.step(&rules, &open, &voice("radio", "demon")), None);
        assert!(switcher.status(&rules).unwrap().overridden);
        assert_eq!(
            switcher.step(&rules, &running(&[]), &voice("radio", "demon")),
            None
        );
    }

    #[test]
    fn moving_between_rules_keeps_the_original_state_to_restore() {
        let rules = config(vec![
            rule("game", "VALORANT.exe", "broadcast"),
            rule("editor", "notepad.exe", "radio"),
        ]);
        let mut switcher = ProfileSwitcher::default();
        assert_eq!(
            switcher.step(
                &rules,
                &running(&["notepad.exe"]),
                &voice("natural", "none")
            ),
            apply("radio", None)
        );
        // The higher-priority game starts.
        assert_eq!(
            switcher.step(
                &rules,
                &running(&["notepad.exe", "valorant.exe"]),
                &voice("radio", "none")
            ),
            apply("broadcast", None)
        );
        // The game exits; the editor still runs.
        assert_eq!(
            switcher.step(
                &rules,
                &running(&["notepad.exe"]),
                &voice("broadcast", "none")
            ),
            apply("radio", None)
        );
        assert_eq!(
            switcher.step(&rules, &running(&[]), &voice("radio", "none")),
            restore(Some("natural"), None)
        );
    }

    #[test]
    fn a_rule_without_a_character_after_one_with_a_character_puts_the_character_back() {
        let mut game = rule("game", "VALORANT.exe", "broadcast");
        game.character = Some("robot".to_owned());
        let rules = config(vec![game, rule("editor", "notepad.exe", "radio")]);
        let mut switcher = ProfileSwitcher::default();
        switcher.step(
            &rules,
            &running(&["notepad.exe", "valorant.exe"]),
            &voice("natural", "none"),
        );
        assert_eq!(
            switcher.step(
                &rules,
                &running(&["notepad.exe"]),
                &voice("broadcast", "robot")
            ),
            apply("radio", Some("none"))
        );
        assert_eq!(
            switcher.step(&rules, &running(&[]), &voice("radio", "none")),
            restore(Some("natural"), Some("none"))
        );
    }

    #[test]
    fn editing_the_active_rule_applies_the_new_preset_and_keeps_the_restore_point() {
        let mut rules = config(vec![rule("a", "notepad.exe", "radio")]);
        let mut switcher = ProfileSwitcher::default();
        let open = running(&["notepad.exe"]);
        switcher.step(&rules, &open, &voice("natural", "none"));
        rules.rules[0].preset = "broadcast".to_owned();
        assert_eq!(
            switcher.step(&rules, &open, &voice("radio", "none")),
            apply("broadcast", None)
        );
        assert_eq!(
            switcher.step(&rules, &running(&[]), &voice("broadcast", "none")),
            restore(Some("natural"), None)
        );
    }

    #[test]
    fn turning_the_feature_off_restores_the_previous_voice() {
        let mut rules = config(vec![rule("a", "notepad.exe", "radio")]);
        let mut switcher = ProfileSwitcher::default();
        let open = running(&["notepad.exe"]);
        switcher.step(&rules, &open, &voice("natural", "none"));
        rules.enabled = false;
        assert_eq!(
            switcher.step(&rules, &open, &voice("radio", "none")),
            restore(Some("natural"), None)
        );
    }

    #[test]
    fn a_failed_switch_restores_nothing() {
        let rules = config(vec![rule("a", "notepad.exe", "gone")]);
        let mut switcher = ProfileSwitcher::default();
        let open = running(&["notepad.exe"]);
        let before = voice("natural", "none");
        switcher.step(&rules, &open, &before);
        switcher.mark_failed();
        assert_eq!(switcher.step(&rules, &open, &before), None);
        assert_eq!(switcher.step(&rules, &running(&[]), &before), None);
    }

    #[test]
    fn rules_are_stored_in_the_preferences_and_the_frontend_cannot_overwrite_them() {
        let mut service = AudioService::new();
        assert_eq!(service.app_profiles(), AppProfilesConfig::default());
        let stored = service
            .set_app_profiles(config(vec![rule("a", r"C:\x\notepad.exe", "radio")]))
            .unwrap();
        assert_eq!(stored.rules[0].process, "notepad.exe");
        service
            .set_frontend_ui_prefs(json!({ "theme": "dark", APP_PROFILES_KEY: {} }))
            .unwrap();
        assert_eq!(service.app_profiles(), stored);
        assert_eq!(service.ui_prefs()["theme"], "dark");
    }

    /// End to end on the real process list: a rule for this test binary switches the preset,
    /// and an observation without it restores the previous one.
    #[cfg(windows)]
    #[test]
    fn the_real_process_probe_drives_a_switch_and_a_restore() {
        let own = std::env::current_exe().unwrap();
        let own_name = own.file_name().unwrap().to_string_lossy().into_owned();
        let observation = probe_processes();
        assert!(observation.running.contains(&process_key(&own_name)));

        let mut service = AudioService::new();
        let before = service.settings().preset;
        let target = crate::list_presets()
            .into_iter()
            .find(|id| Some(*id) != before.as_deref())
            .unwrap();
        service
            .set_app_profiles(config(vec![rule("self", &own_name, target)]))
            .unwrap();
        let mut runtime = AppProfilesRuntime::default();
        let outcome = runtime.tick(&mut service, &observation);
        assert!(outcome.status_changed && outcome.values.is_some());
        assert_eq!(service.settings().preset.as_deref(), Some(target));
        let outcome = runtime.tick(&mut service, &ProcessObservation::default());
        assert!(outcome.status_changed && outcome.status.is_none());
        assert_eq!(service.settings().preset, before);
    }

    #[test]
    fn stored_rules_are_read_leniently_and_sanitized() {
        let stored = json!({
            "enabled": true,
            "rules": [
                { "id": "a", "process": r"C:\Games\VALORANT.exe ", "preset": "radio" },
                { "id": "a", "process": "notepad.exe", "preset": "radio" },
                { "id": "b", "process": "", "preset": "radio" },
                { "id": "c", "process": "notepad.exe" },
                { "id": "d", "process": "obs64.exe", "preset": "broadcast", "character": " ",
                  "enabled": false, "trigger": "foreground" },
                "garbage"
            ]
        });
        let config = AppProfilesConfig::from_value_lenient(Some(&stored));
        assert!(config.enabled);
        assert_eq!(config.rules.len(), 2);
        assert_eq!(config.rules[0].process, "VALORANT.exe");
        assert!(config.rules[0].enabled, "enabled by default");
        assert_eq!(config.rules[1].character, None);
        assert_eq!(config.rules[1].trigger, ProfileTrigger::Foreground);
        assert!(!config.rules[1].enabled);
        assert_eq!(
            AppProfilesConfig::from_value_lenient(None),
            AppProfilesConfig::default()
        );
        assert!(!AppProfilesConfig::default().enabled, "off by default");
    }
}

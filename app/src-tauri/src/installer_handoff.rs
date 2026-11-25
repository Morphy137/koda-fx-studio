//! Choices made in the Koda FX Setup wizard that the application applies on its next launch.
//!
//! The setup writes [`HANDOFF_FILE_NAME`] into the data folder (`%APPDATA%\KodaFX`) instead of
//! touching the settings file or the registry itself: the application stays the only writer of
//! its settings and of the start with Windows entry. The file is consumed (deleted) once read.

use std::path::Path;

use fs_core_service::{AudioService, BehaviorPatch};
use serde::Deserialize;

/// File name inside the data folder. Keep in sync with `tools/setup` (`HANDOFF_FILE_NAME`).
pub const HANDOFF_FILE_NAME: &str = "setup-handoff.json";

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Handoff {
    launch_at_login: Option<bool>,
}

/// The behaviour changes `json` asks for; anything unreadable asks for nothing.
fn parse(json: &str) -> BehaviorPatch {
    let handoff: Handoff = serde_json::from_str(json).unwrap_or_default();
    BehaviorPatch {
        launch_at_login: handoff.launch_at_login,
        ..BehaviorPatch::default()
    }
}

/// Applies and deletes the hand-off file in `data_dir`, if there is one. The start with Windows
/// entry itself follows when the application reconciles it at start-up.
pub fn consume(data_dir: &Path, service: &mut AudioService) {
    let path = data_dir.join(HANDOFF_FILE_NAME);
    let Ok(json) = std::fs::read_to_string(&path) else {
        return;
    };
    let patch = parse(&json);
    service.update_behavior(patch);
    tracing::info!(?patch, "applied the choices made in Koda FX Setup");
    if let Err(error) = std::fs::remove_file(&path) {
        tracing::warn!(%error, "could not delete the setup hand-off file");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_start_with_windows_choice() {
        assert_eq!(
            parse(r#"{"launch_at_login":true}"#).launch_at_login,
            Some(true)
        );
        assert_eq!(
            parse(r#"{"launch_at_login":false}"#).launch_at_login,
            Some(false)
        );
    }

    #[test]
    fn missing_or_broken_content_changes_nothing() {
        assert_eq!(parse("{}"), BehaviorPatch::default());
        assert_eq!(parse("not json"), BehaviorPatch::default());
        assert_eq!(
            parse(r#"{"launch_at_login":"yes"}"#),
            BehaviorPatch::default()
        );
    }
}

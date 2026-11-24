//! What the application was doing when it last ran, so the next launch can pick up from there:
//! whether the engine was on and where the main window was. Persisted in `settings.json` under
//! `last_session`; never edited by the user directly.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Smallest window edge accepted from disk, in physical pixels. Anything smaller is a
/// corrupted value (the window itself enforces a larger minimum).
const MIN_WINDOW_EDGE: u32 = 200;
/// Largest window edge accepted from disk, in physical pixels.
const MAX_WINDOW_EDGE: u32 = 16_384;
/// Windows parks minimised windows at -32000; real desktops stay well inside this range.
const MAX_COORDINATE: i32 = 30_000;

/// Position and size of the main window, in physical pixels (outer position, inner size).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowGeometry {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    /// The window was maximised; `x`/`y`/`width`/`height` are then its restored bounds.
    pub maximized: bool,
}

impl WindowGeometry {
    /// True when the values can describe a real window on a real desktop.
    pub fn is_plausible(&self) -> bool {
        let edge = MIN_WINDOW_EDGE..=MAX_WINDOW_EDGE;
        let coordinate = -MAX_COORDINATE..=MAX_COORDINATE;
        edge.contains(&self.width)
            && edge.contains(&self.height)
            && coordinate.contains(&self.x)
            && coordinate.contains(&self.y)
    }
}

/// The recorded state of the last run.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct LastSession {
    /// Whether the user left the engine running. `None` until the engine was first started or
    /// stopped by a user action.
    pub engine_running: Option<bool>,
    /// The main window's last bounds. `None` until the window was first moved or resized.
    pub window: Option<WindowGeometry>,
}

impl LastSession {
    /// The state in `value`, field by field: anything missing, wrongly typed or implausible is
    /// forgotten.
    pub(crate) fn from_value_lenient(value: Option<&Value>) -> Self {
        let Some(Value::Object(map)) = value else {
            return Self::default();
        };
        Self {
            engine_running: map.get("engine_running").and_then(Value::as_bool),
            window: map
                .get("window")
                .and_then(|window| WindowGeometry::deserialize(window).ok())
                .filter(WindowGeometry::is_plausible),
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn geometry() -> WindowGeometry {
        WindowGeometry {
            x: -1200,
            y: 40,
            width: 1180,
            height: 760,
            maximized: true,
        }
    }

    #[test]
    fn a_recorded_session_round_trips() {
        let session = LastSession {
            engine_running: Some(false),
            window: Some(geometry()),
        };
        let value = serde_json::to_value(session).unwrap();
        assert_eq!(LastSession::from_value_lenient(Some(&value)), session);
    }

    #[test]
    fn nothing_is_known_about_a_first_run() {
        assert_eq!(
            LastSession::from_value_lenient(None),
            LastSession::default()
        );
        assert_eq!(
            LastSession::from_value_lenient(Some(&json!("nope"))),
            LastSession::default()
        );
    }

    #[test]
    fn implausible_or_broken_geometry_is_forgotten_but_the_engine_state_is_kept() {
        for window in [
            json!({ "x": -32000, "y": -32000, "width": 1180, "height": 760, "maximized": false }),
            json!({ "x": 0, "y": 0, "width": 10, "height": 760, "maximized": false }),
            json!({ "x": 0, "y": 0, "width": 1180, "height": 99999, "maximized": false }),
            json!({ "x": 0, "y": 0, "width": -5, "height": 760, "maximized": false }),
            json!({ "x": 0, "y": 0 }),
        ] {
            let value = json!({ "engine_running": true, "window": window });
            let parsed = LastSession::from_value_lenient(Some(&value));
            assert_eq!(parsed.window, None, "{value}");
            assert_eq!(parsed.engine_running, Some(true));
        }
    }
}

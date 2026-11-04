//! Orchestration, presets, settings and the API consumed by the UI.

use serde::Serialize;

/// Static application metadata exposed to the UI.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct AppInfo {
    pub version: &'static str,
}

impl AppInfo {
    pub fn current() -> Self {
        Self {
            version: env!("CARGO_PKG_VERSION"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exposes_crate_version() {
        assert_eq!(AppInfo::current().version, env!("CARGO_PKG_VERSION"));
    }
}

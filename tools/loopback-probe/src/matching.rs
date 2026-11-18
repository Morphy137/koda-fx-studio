//! Resolves `--name <substring>` to a single PID using the audio session list.

use crate::error::{ProbeError, Result};

/// A process that owns at least one audio session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionProcess {
    pub pid: u32,
    pub executable: Option<String>,
}

/// Returns the only PID whose executable name contains `needle` (case-insensitive).
pub fn resolve_unique_pid(processes: &[SessionProcess], needle: &str) -> Result<u32> {
    let mut matches = matching_processes(processes, needle);
    match matches.len() {
        0 => Err(ProbeError::new(format!(
            "no process with an audio session matches `{needle}` (run `sessions --all`)"
        ))),
        1 => Ok(matches.remove(0).pid),
        _ => Err(ProbeError::new(format!(
            "`{needle}` matches several processes, use --pid instead: {}",
            describe(&matches)
        ))),
    }
}

/// Distinct (by PID) processes whose executable contains `needle`, ignoring PID 0.
fn matching_processes<'a>(
    processes: &'a [SessionProcess],
    needle: &str,
) -> Vec<&'a SessionProcess> {
    let needle = needle.to_lowercase();
    let mut matches: Vec<&SessionProcess> = Vec::new();
    for process in processes {
        let Some(executable) = &process.executable else {
            continue;
        };
        if process.pid == 0 || !executable.to_lowercase().contains(&needle) {
            continue;
        }
        if matches.iter().all(|known| known.pid != process.pid) {
            matches.push(process);
        }
    }
    matches
}

fn describe(processes: &[&SessionProcess]) -> String {
    processes
        .iter()
        .map(|process| {
            format!(
                "{} ({})",
                process.executable.as_deref().unwrap_or("?"),
                process.pid
            )
        })
        .collect::<Vec<_>>()
        .join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn process(pid: u32, executable: Option<&str>) -> SessionProcess {
        SessionProcess {
            pid,
            executable: executable.map(str::to_owned),
        }
    }

    fn sample_processes() -> Vec<SessionProcess> {
        vec![
            process(0, Some("System")),
            process(100, Some("Discord.exe")),
            process(200, Some("chrome.exe")),
            process(200, Some("chrome.exe")),
            process(300, Some("chrome.exe")),
            process(400, None),
        ]
    }

    #[test]
    fn unique_match_is_case_insensitive() {
        assert_eq!(resolve_unique_pid(&sample_processes(), "discord"), Ok(100));
        assert_eq!(resolve_unique_pid(&sample_processes(), "CORD.EX"), Ok(100));
    }

    #[test]
    fn duplicate_sessions_of_one_pid_count_once() {
        let processes = vec![
            process(200, Some("chrome.exe")),
            process(200, Some("chrome.exe")),
        ];
        assert_eq!(resolve_unique_pid(&processes, "chrome"), Ok(200));
    }

    #[test]
    fn several_pids_are_ambiguous() {
        let error = resolve_unique_pid(&sample_processes(), "chrome").unwrap_err();
        assert!(error.to_string().contains("chrome.exe (200)"));
        assert!(error.to_string().contains("chrome.exe (300)"));
    }

    #[test]
    fn no_match_and_system_session_are_rejected() {
        assert!(resolve_unique_pid(&sample_processes(), "spotify").is_err());
        assert!(resolve_unique_pid(&sample_processes(), "system").is_err());
    }
}

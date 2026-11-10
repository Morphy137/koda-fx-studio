//! Start-up handshake, shutdown and error collection for the audio worker threads.

use std::sync::mpsc::Receiver;
use std::thread::JoinHandle;
use std::time::Duration;

use crate::error::{ProbeError, Result};
use crate::flow::Flow;
use crate::stats::SharedStats;
use crate::stream::StreamReport;

/// How long to wait for a stream to report that it is open.
const STARTUP_TIMEOUT: Duration = Duration::from_secs(15);

pub type ReportReceiver = Receiver<std::result::Result<StreamReport, ProbeError>>;

/// Waits for the negotiated parameters of a stream, or the reason it could not be opened.
pub fn receive_report(receiver: &ReportReceiver, flow: Flow) -> Result<StreamReport> {
    match receiver.recv_timeout(STARTUP_TIMEOUT) {
        Ok(Ok(report)) => Ok(report),
        Ok(Err(error)) => Err(ProbeError::new(format!("{} stream: {error}", flow.label()))),
        Err(_) => Err(ProbeError::new(format!(
            "{} thread did not report within {} s",
            flow.label(),
            STARTUP_TIMEOUT.as_secs()
        ))),
    }
}

/// Joins every thread; returns true when any of them panicked.
pub fn join_threads(handles: impl IntoIterator<Item = JoinHandle<()>>) -> bool {
    // Every thread must be joined, so count instead of short-circuiting with `any`.
    let panicked_threads = handles
        .into_iter()
        .map(|handle| handle.join().is_err())
        .filter(|panicked| *panicked)
        .count();
    panicked_threads > 0
}

/// Turns recorded WASAPI errors and thread panics into one error.
pub fn check_fatal(stats: &SharedStats, flows: &[Flow], panicked: bool) -> Result<()> {
    let mut problems = Vec::new();
    for flow in flows {
        if let Some(code) = stats.fatal_error(*flow) {
            problems.push(format!(
                "{} thread stopped on a WASAPI error (HRESULT 0x{code:08X})",
                flow.label()
            ));
        }
    }
    if panicked {
        problems.push("an audio thread panicked".to_owned());
    }
    if problems.is_empty() {
        return Ok(());
    }
    Err(ProbeError::new(problems.join("; ")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_errors_and_no_panic_is_ok() {
        let stats = SharedStats::default();
        assert!(check_fatal(&stats, &[Flow::Capture, Flow::Render], false).is_ok());
    }

    #[test]
    fn recorded_error_is_reported_for_watched_flows_only() {
        let stats = SharedStats::default();
        stats.record_fatal(Flow::Render, 0x8889_0004);
        assert!(check_fatal(&stats, &[Flow::Capture], false).is_ok());
        let message = check_fatal(&stats, &[Flow::Capture, Flow::Render], false)
            .unwrap_err()
            .to_string();
        assert!(message.contains("render thread stopped"));
        assert!(message.contains("0x88890004"));
    }

    #[test]
    fn panic_is_reported() {
        let stats = SharedStats::default();
        let message = check_fatal(&stats, &[Flow::Capture], true)
            .unwrap_err()
            .to_string();
        assert!(message.contains("panicked"));
    }
}

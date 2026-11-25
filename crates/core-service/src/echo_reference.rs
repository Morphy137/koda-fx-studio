//! The loopback reference of a session's echo canceller: started and stopped with the engine.
//!
//! The capture itself lives in `fs-audio-engine` (WASAPI); this module only connects it to the
//! canceller's ring and turns its state changes into log lines (the thread cannot log).

use fs_audio_engine::{ReferenceCapture, ReferenceCaptureState, ReferenceSink};
use fs_echo_cancel::ReferenceProducer;

/// The canceller's ring producer, seen by the engine as a reference sink.
pub(crate) struct EchoReferenceSink(ReferenceProducer);

impl ReferenceSink for EchoReferenceSink {
    fn push_interleaved(&mut self, samples: &[f32], channels: usize) {
        self.0.push_interleaved(samples, channels);
    }

    fn push_silence(&mut self, frames: usize) {
        self.0.push_silence(frames);
    }

    fn set_stream_open(&mut self, open: bool) {
        self.0.set_stream_open(open);
    }
}

/// The running reference thread of one engine session (if it could be started).
pub(crate) struct EchoReference {
    capture: Option<ReferenceCapture<EchoReferenceSink>>,
    reported: Option<(ReferenceCaptureState, u32)>,
}

impl EchoReference {
    /// Starts the loopback thread feeding `producer`. Without a producer (or if the thread cannot
    /// be spawned) the canceller simply has no reference and removes nothing.
    pub(crate) fn start(producer: Option<ReferenceProducer>) -> Self {
        let capture = producer.and_then(|producer| {
            ReferenceCapture::start(EchoReferenceSink(producer))
                .inspect_err(|_| {
                    tracing::warn!(
                        "cannot start the echo reference thread; echo cancellation is idle"
                    );
                })
                .ok()
        });
        Self {
            capture,
            reported: None,
        }
    }

    /// Logs the reference state when it changed since the last call.
    pub(crate) fn watch(&mut self) {
        let Some(capture) = &self.capture else {
            return;
        };
        let status = capture.status();
        let current = (status.state(), status.last_error_hresult());
        if self.reported == Some(current) {
            return;
        }
        self.reported = Some(current);
        match current {
            (ReferenceCaptureState::Running, _) => tracing::info!(
                streams_opened = status.streams_opened(),
                gaps_filled = status.gaps_filled(),
                "echo reference loopback running"
            ),
            (ReferenceCaptureState::Retrying, hresult) => tracing::warn!(
                hresult = format_args!("0x{hresult:08X}"),
                "echo reference loopback unavailable; retrying"
            ),
            (ReferenceCaptureState::Opening | ReferenceCaptureState::Stopped, _) => {}
        }
    }

    /// Stops the thread. The ring dies with the session's chain, so the sink is not kept.
    pub(crate) fn stop(self) {
        if let Some(capture) = self.capture {
            let _ = capture.stop();
        }
    }
}

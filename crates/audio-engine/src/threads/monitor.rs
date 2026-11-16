//! Monitor thread: plays the processed voice and the post-chain source to the monitoring device
//! (shared mode).
//!
//! The stream is opened only while voice or source monitoring is enabled and released again
//! after the gain has faded to silence, so nothing is rendered to the monitoring device while
//! both are off.
//! Opening and closing happen between streams (setup phase); the loop that services the device
//! never allocates, locks or logs.

use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use rtrb::Consumer;
use windows::Win32::Media::Audio::IMMDeviceEnumerator;

use super::{
    E_FAIL_BITS, EVENT_WAIT_TIMEOUT_MS, ExitGuard, RealtimeThread, SetupFailure, SetupMessage,
    SetupSender, enter_realtime_thread, fill_levels, spawn_error, wait_for_start_gate,
};
use crate::devices::DeviceInfo;
use crate::drift::{DriftCompensator, DriftSettings, MONITOR_FILL_MARGIN_MS};
use crate::error::{EngineError, Result, hresult_bits};
use crate::format::ENGINE_SAMPLE_RATE;
use crate::gain::SmoothedGain;
use crate::render::{RenderLoop, StereoSource};
use crate::shared::SharedState;
use crate::signals::StreamSignals;
use crate::status::StreamRole;
use crate::streams::open_monitor;
use crate::sys::{WaitOutcome, create_enumerator};

/// How often the idle thread checks whether monitoring was switched on.
const IDLE_POLL: Duration = Duration::from_millis(50);
/// Gain of the open monitor stream (the real gains are applied before the ring).
const UNITY_GAIN: f32 = 1.0;
/// Fill level used until the capture period is known (replaced when a stream starts).
const PLACEHOLDER_FILL_FRAMES: usize = 1;

pub struct MonitorArgs {
    pub shared: Arc<SharedState>,
    pub signals: Arc<StreamSignals>,
    pub endpoint: DeviceInfo,
    pub ring: Consumer<[f32; 2]>,
    pub setup: SetupSender,
}

/// The monitor thread. Joining it returns the ring so the monitor path can restart (on the same
/// or another device) without touching the capture thread that feeds it.
pub struct MonitorThread {
    pub handle: JoinHandle<Consumer<[f32; 2]>>,
    pub signals: Arc<StreamSignals>,
}

pub fn spawn(args: MonitorArgs) -> Result<MonitorThread> {
    let signals = Arc::clone(&args.signals);
    let handle = thread::Builder::new()
        .name("fs-monitor".to_owned())
        .spawn(move || thread_main(args))
        .map_err(|error| spawn_error(StreamRole::Monitor, &error))?;
    Ok(MonitorThread { handle, signals })
}

fn thread_main(args: MonitorArgs) -> Consumer<[f32; 2]> {
    let _exit = ExitGuard::new(Arc::clone(&args.signals), StreamRole::Monitor);
    let setup = args.setup.clone();
    match MonitorWorker::prepare(args) {
        Ok(worker) => worker.run(),
        Err(failure) => {
            let _ = setup.send(SetupMessage::Failed {
                error: failure.error,
            });
            failure.returned
        }
    }
}

/// Reads the monitor ring and handles the on/off lifecycle. The voice and source gains are
/// already in the ring (see the post-chain mix); the smoothed gain here only fades the whole
/// stream in and out so opening and closing it never clicks.
struct MonitorSource {
    compensator: DriftCompensator<[f32; 2]>,
    gain: SmoothedGain,
    shared: Arc<SharedState>,
}

impl MonitorSource {
    /// True once monitoring is off and the fade-out has reached silence.
    fn ready_to_close(&self) -> bool {
        !self.shared.monitor_needed() && self.gain.is_silent()
    }

    /// Returns to the idle state: nothing queued, capture stops feeding the ring.
    fn reset_for_close(&mut self) {
        self.compensator.flush();
        self.gain.reset_to_silence();
        self.shared.set_monitor_feed(false);
        self.shared.monitor.mark_idle();
    }
}

impl StereoSource for MonitorSource {
    fn fill(&mut self, out: &mut [[f32; 2]]) -> bool {
        let lead = self.shared.capture_lead_frames(Instant::now());
        self.fill_with_capture_lead(out, lead)
    }
}

impl MonitorSource {
    /// Fills one device request. `capture_lead_frames` is the part of the last capture burst
    /// that arrived ahead of a steady producer: the monitor requests a whole capture period at a
    /// time, so without it the controller would see the fill jump by a burst whenever drift
    /// moves a burst across a request.
    fn fill_with_capture_lead(&mut self, out: &mut [[f32; 2]], capture_lead_frames: f64) -> bool {
        let enabled = self.shared.monitor_needed();
        if !enabled && self.gain.is_silent() {
            self.compensator.flush();
            self.shared.set_monitor_feed(false);
            return false;
        }
        if enabled {
            self.shared.set_monitor_feed(true);
        }
        let report = self
            .compensator
            .pull_with_producer_lead(out, capture_lead_frames);
        self.shared
            .monitor
            .record_pull(&report, self.compensator.is_primed());
        if !report.audible {
            return false;
        }
        let target = if enabled { UNITY_GAIN } else { 0.0 };
        self.gain.apply_stereo(out, target);
        if report.underrun_frames > 0 {
            // Fade back in after the re-priming instead of jumping to the old gain.
            self.gain.reset_to_silence();
        }
        true
    }
}

/// Field order matters: the stream is released before MMCSS and COM are torn down.
struct MonitorWorker {
    pending: Option<RenderLoop>,
    source: MonitorSource,
    endpoint: DeviceInfo,
    enumerator: IMMDeviceEnumerator,
    setup: SetupSender,
    shared: Arc<SharedState>,
    signals: Arc<StreamSignals>,
    _realtime: RealtimeThread,
}

impl MonitorWorker {
    /// Opens the stream right away only if monitoring is already enabled; otherwise the thread
    /// idles without touching the device.
    fn prepare(args: MonitorArgs) -> std::result::Result<Self, SetupFailure<Consumer<[f32; 2]>>> {
        let MonitorArgs {
            shared,
            signals,
            endpoint,
            ring,
            setup,
        } = args;
        let (realtime, enumerator) = match enter_and_enumerate() {
            Ok(parts) => parts,
            Err(error) => {
                return Err(SetupFailure {
                    error,
                    returned: ring,
                });
            }
        };
        let settings = DriftSettings::new(
            ENGINE_SAMPLE_RATE,
            PLACEHOLDER_FILL_FRAMES,
            PLACEHOLDER_FILL_FRAMES,
        );
        let mut worker = Self {
            pending: None,
            source: MonitorSource {
                compensator: DriftCompensator::new(ring, settings),
                gain: SmoothedGain::new(),
                shared: Arc::clone(&shared),
            },
            endpoint,
            enumerator,
            setup,
            shared,
            signals,
            _realtime: realtime,
        };
        if worker.shared.monitor_needed() {
            match worker.open_stream() {
                Ok(render) => worker.pending = Some(render),
                Err(error) => {
                    return Err(SetupFailure {
                        error,
                        returned: worker.source.compensator.into_consumer(),
                    });
                }
            }
        }
        Ok(worker)
    }

    fn open_stream(&self) -> Result<RenderLoop> {
        let opened = open_monitor(&self.enumerator, &self.endpoint)?;
        self.setup
            .send(SetupMessage::Opened(opened.info.clone()))
            .map_err(|_| EngineError::ThreadEnded {
                role: StreamRole::Monitor,
            })?;
        Ok(RenderLoop::new(opened))
    }

    /// Runs until stopped and returns the ring.
    fn run(mut self) -> Consumer<[f32; 2]> {
        if wait_for_start_gate(&self.signals) {
            self.serve_until_stopped();
        }
        self.source.compensator.into_consumer()
    }

    fn serve_until_stopped(&mut self) {
        while !self.signals.stop_requested() {
            let render = match self.pending.take() {
                Some(render) => render,
                None => match self.open_when_enabled() {
                    Some(render) => render,
                    None => continue,
                },
            };
            self.play(render);
        }
    }

    /// Idles until monitoring is switched on, then opens the stream. `None` means "check again".
    fn open_when_enabled(&self) -> Option<RenderLoop> {
        if !self.shared.monitor_needed() {
            thread::park_timeout(IDLE_POLL);
            return None;
        }
        match self.open_stream() {
            Ok(render) => Some(render),
            Err(error) => {
                let hresult = error.hresult().unwrap_or(E_FAIL_BITS);
                self.signals.record_fatal(StreamRole::Monitor, hresult);
                None
            }
        }
    }

    /// Runs one stream until monitoring is off and faded out, a stop is requested or it fails.
    fn play(&mut self, mut render: RenderLoop) {
        let (target, priming) = fill_levels(
            &self.shared,
            MONITOR_FILL_MARGIN_MS,
            render.request_frames(),
        );
        self.source.compensator.set_fill_levels(target, priming);
        if let Err(error) = render.start() {
            self.signals
                .record_fatal(StreamRole::Monitor, hresult_bits(&error));
            return;
        }
        self.shared.set_monitor_stream_open(true);

        while !self.signals.stop_requested() && !self.source.ready_to_close() {
            match render.wait(EVENT_WAIT_TIMEOUT_MS) {
                WaitOutcome::Signaled => {
                    if let Err(error) = render.service(&mut self.source) {
                        self.signals
                            .record_fatal(StreamRole::Monitor, hresult_bits(&error));
                    }
                }
                WaitOutcome::TimedOut => {}
                WaitOutcome::Failed => self.signals.record_fatal(StreamRole::Monitor, E_FAIL_BITS),
            }
        }
        render.stop();
        drop(render);
        self.shared.set_monitor_stream_open(false);
        self.source.reset_for_close();
    }
}

/// Real-time registration plus the thread's own enumerator.
fn enter_and_enumerate() -> Result<(RealtimeThread, IMMDeviceEnumerator)> {
    let realtime = enter_realtime_thread()?;
    let enumerator = create_enumerator()?;
    Ok((realtime, enumerator))
}

#[cfg(test)]
#[path = "monitor_tests.rs"]
mod tests;

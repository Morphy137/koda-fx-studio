//! Offline measurements of the monitor path, without devices: the capture pipeline feeds the
//! monitor ring, the monitor source reads it through its drift compensator and the result is
//! encoded exactly as the shared-mode monitor stream receives it. The cable path is driven from
//! the same capture blocks so both outputs can be compared.

use std::sync::Arc;

use fs_dsp::processor::{AudioBuffer, ProcessSpec, Processor};
use rtrb::RingBuffer;

use super::MonitorSource;
use crate::convert::write_stereo_as_frames;
use crate::drift::{
    CABLE_FILL_MARGIN_MS, DriftCompensator, DriftSettings, MONITOR_FILL_MARGIN_MS,
    RING_CAPACITY_FRAMES, producer_lead_frames,
};
use crate::gain::SmoothedGain;
use crate::pipeline::CapturePipeline;
use crate::shared::SharedState;
use crate::status::SampleFormat;
use crate::threads::fill_levels;

const RATE: u32 = 48_000;
const SAMPLE_RATE: f64 = RATE as f64;
const CAPTURE_PERIOD: usize = 480;
/// Shared-mode engine period of the headphones (10 ms).
const MONITOR_REQUEST: usize = 480;
/// Exclusive-mode cable buffer measured in phase 0 (2 ms).
const CABLE_REQUEST: usize = 96;
const TONE_HZ: f64 = 997.0;
const TONE_AMPLITUDE: f64 = 0.25;
/// Arrival jitter of the capture bursts, in seconds (as in the drift simulations).
const BURST_JITTER_S: f64 = 0.002;
/// Analysis window: 100 ms.
const WINDOW: usize = 4_800;
/// The PI loop settles in about ten seconds; THD+N is measured after this.
const WARM_UP_S: f64 = 15.0;
const PCM24_FULL_SCALE: f64 = 8_388_607.0;
/// Frequency search around the nominal tone, in parts per million (wider than the ratio limit).
const SEARCH_SPAN_PPM: f64 = 1_500.0;
const SEARCH_STEPS: i32 = 16;
const SEARCH_REFINEMENTS: usize = 5;
const PPM: f64 = 1.0e-6;

struct Identity;

impl Processor for Identity {
    fn prepare(&mut self, _spec: &ProcessSpec) {}
    fn process(&mut self, _buffer: &mut AudioBuffer) {}
    fn reset(&mut self) {}
}

/// Deterministic jitter source (xorshift) so the simulation is reproducible.
struct Jitter(u64);

impl Jitter {
    fn next_fraction(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// The capture side, the monitor source and a cable reader wired as in a running session.
struct Rig {
    shared: Arc<SharedState>,
    pipeline: CapturePipeline,
    monitor: MonitorSource,
    cable: DriftCompensator<[f32; 2]>,
}

fn rig(monitor_gain_db: f32) -> Rig {
    let shared = Arc::new(SharedState::new(true, monitor_gain_db));
    shared.set_capture_period_frames(CAPTURE_PERIOD as u32);
    let (cable_producer, cable_consumer) = RingBuffer::new(RING_CAPACITY_FRAMES);
    let (monitor_producer, monitor_consumer) = RingBuffer::new(RING_CAPACITY_FRAMES);
    let pipeline = CapturePipeline::new(
        Box::new(Identity),
        CAPTURE_PERIOD as u32,
        Arc::clone(&shared),
        cable_producer,
        Some(monitor_producer),
    );
    let (monitor_target, monitor_priming) =
        fill_levels(&shared, MONITOR_FILL_MARGIN_MS, MONITOR_REQUEST);
    let (cable_target, cable_priming) = fill_levels(&shared, CABLE_FILL_MARGIN_MS, CABLE_REQUEST);
    Rig {
        pipeline,
        monitor: MonitorSource {
            compensator: DriftCompensator::new(
                monitor_consumer,
                DriftSettings::new(RATE, monitor_target, monitor_priming),
            ),
            gain: SmoothedGain::new(),
            shared: Arc::clone(&shared),
        },
        cable: DriftCompensator::new(
            cable_consumer,
            DriftSettings::new(RATE, cable_target, cable_priming),
        ),
        shared,
    }
}

/// One simulated session.
#[derive(Clone, Copy)]
struct Scenario {
    seconds: f64,
    jitter_s: f64,
    /// Whether the monitor is told how early the last capture burst arrived (the fix).
    monitor_uses_capture_lead: bool,
}

impl Scenario {
    fn fixed(seconds: f64) -> Self {
        Self {
            seconds,
            jitter_s: BURST_JITTER_S,
            monitor_uses_capture_lead: true,
        }
    }
}

/// What the two devices received, decoded back to `f32` (left channel; the right one is
/// checked to be identical).
struct Captured {
    monitor: Vec<f32>,
    cable: Vec<f32>,
}

fn decode_float(bytes: &[u8], frames: usize, out: &mut Vec<f32>) {
    for [l0, l1, l2, l3, r0, r1, r2, r3] in bytes.as_chunks::<8>().0.iter().take(frames) {
        let left = f32::from_le_bytes([*l0, *l1, *l2, *l3]);
        let right = f32::from_le_bytes([*r0, *r1, *r2, *r3]);
        assert_eq!(left.to_bits(), right.to_bits(), "monitor channels differ");
        out.push(left);
    }
}

fn decode_pcm24(bytes: &[u8], frames: usize, out: &mut Vec<f32>) {
    for [l0, l1, l2, r0, r1, r2] in bytes.as_chunks::<6>().0.iter().take(frames) {
        let left = i32::from_le_bytes([0, *l0, *l1, *l2]) >> 8;
        let right = i32::from_le_bytes([0, *r0, *r1, *r2]) >> 8;
        assert_eq!(left, right, "cable channels differ");
        out.push((f64::from(left) / PCM24_FULL_SCALE) as f32);
    }
}

/// Runs the session for `seconds`. The capture clock is offset by `capture_ppm(t)` relative to
/// the output clocks (both outputs run at exactly 48 kHz); `signal(n)` is the n-th captured
/// sample.
fn simulate(
    rig: &mut Rig,
    scenario: Scenario,
    capture_ppm: impl Fn(f64) -> f64,
    signal: impl Fn(usize) -> f32,
) -> Captured {
    let mut captured = Captured {
        monitor: Vec::new(),
        cable: Vec::new(),
    };
    let mut jitter = Jitter(0x9E37_79B9_7F4A_7C15);
    let mut burst = vec![0.0f32; CAPTURE_PERIOD];
    let mut monitor_block = vec![[0.0f32; 2]; MONITOR_REQUEST];
    let mut monitor_bytes = vec![0u8; MONITOR_REQUEST * 8];
    let mut cable_block = vec![[0.0f32; 2]; CABLE_REQUEST];
    let mut cable_bytes = vec![0u8; CABLE_REQUEST * 6];

    let monitor_interval = MONITOR_REQUEST as f64 / SAMPLE_RATE;
    let cable_interval = CABLE_REQUEST as f64 / SAMPLE_RATE;
    // Arbitrary phases between the three clocks.
    let mut next_monitor = 0.003_7;
    let mut next_cable = 0.000_9;
    let mut nominal_burst = 0.0f64;
    let mut next_burst = nominal_burst;
    let mut captured_frames = 0usize;
    let mut last_burst = f64::NEG_INFINITY;
    loop {
        let now = next_burst.min(next_monitor).min(next_cable);
        if now > scenario.seconds {
            break;
        }
        if now == next_burst {
            for (offset, slot) in burst.iter_mut().enumerate() {
                *slot = signal(captured_frames + offset);
            }
            captured_frames += CAPTURE_PERIOD;
            rig.pipeline
                .process_packet(&burst, 1, CAPTURE_PERIOD, false);
            last_burst = now;
            let rate = SAMPLE_RATE * (1.0 + capture_ppm(nominal_burst) * PPM);
            nominal_burst += CAPTURE_PERIOD as f64 / rate;
            next_burst = nominal_burst + scenario.jitter_s * jitter.next_fraction();
        } else if now == next_monitor {
            let lead = if scenario.monitor_uses_capture_lead {
                producer_lead_frames(CAPTURE_PERIOD as u32, now - last_burst, RATE)
            } else {
                0.0
            };
            if !rig.monitor.fill_with_capture_lead(&mut monitor_block, lead) {
                monitor_block.fill([0.0; 2]);
            }
            write_stereo_as_frames(SampleFormat::Float32, 2, &monitor_block, &mut monitor_bytes);
            decode_float(&monitor_bytes, MONITOR_REQUEST, &mut captured.monitor);
            next_monitor += monitor_interval;
        } else {
            let report = rig.cable.pull(&mut cable_block);
            rig.shared.cable.record_pull(&report, rig.cable.is_primed());
            write_stereo_as_frames(SampleFormat::Pcm24Packed, 2, &cable_block, &mut cable_bytes);
            decode_pcm24(&cable_bytes, CABLE_REQUEST, &mut captured.cable);
            next_cable += cable_interval;
        }
    }
    captured
}

fn sine(n: usize) -> f32 {
    (TONE_AMPLITUDE * (std::f64::consts::TAU * TONE_HZ * n as f64 / SAMPLE_RATE).sin()) as f32
}

/// Energy left after the least-squares fit of a sine at `cycles_per_sample`, and the fit's energy.
fn residual(window: &[f32], cycles_per_sample: f64) -> (f64, f64) {
    let step = std::f64::consts::TAU * cycles_per_sample;
    let (step_sin, step_cos) = step.sin_cos();
    let (mut cc, mut ss, mut cs, mut yc, mut ys, mut yy) = (0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
    let (mut sin, mut cos) = (0.0f64, 1.0f64);
    for &value in window {
        let y = f64::from(value);
        cc += cos * cos;
        ss += sin * sin;
        cs += cos * sin;
        yc += y * cos;
        ys += y * sin;
        yy += y * y;
        (sin, cos) = (
            sin * step_cos + cos * step_sin,
            cos * step_cos - sin * step_sin,
        );
    }
    let determinant = cc * ss - cs * cs;
    let a = (yc * ss - ys * cs) / determinant;
    let b = (ys * cc - yc * cs) / determinant;
    let fit = a * a * cc + b * b * ss + 2.0 * a * b * cs;
    ((yy - fit).max(0.0), fit)
}

/// THD+N of one window in dB (residual relative to the fitted tone), searching the tone
/// frequency around `estimate`. Returns the level and the frequency found.
fn thd_n_db(window: &[f32], estimate: f64) -> (f64, f64) {
    let mut best = estimate;
    let mut span = SEARCH_SPAN_PPM * PPM;
    for _ in 0..SEARCH_REFINEMENTS {
        let centre = best;
        let mut lowest = f64::MAX;
        for step in -SEARCH_STEPS..=SEARCH_STEPS {
            let candidate = centre * (1.0 + span * f64::from(step) / f64::from(SEARCH_STEPS));
            let (error, _) = residual(window, candidate);
            if error < lowest {
                lowest = error;
                best = candidate;
            }
        }
        span /= f64::from(SEARCH_STEPS) / 2.0;
    }
    let (error, fit) = residual(window, best);
    (10.0 * (error / fit).log10(), best)
}

/// THD+N over every whole window after `skip_s`.
struct Profile {
    worst_db: f64,
    median_db: f64,
    /// Windows above -60 dB (an audible glitch inside 100 ms).
    glitched_windows: usize,
    windows: usize,
}

fn thd_n_profile(output: &[f32], skip_s: f64) -> Profile {
    const GLITCH_DB: f64 = -60.0;
    let start = (skip_s * SAMPLE_RATE) as usize;
    let mut levels: Vec<f64> = output
        .get(start..)
        .unwrap_or_default()
        .as_chunks::<WINDOW>()
        .0
        .iter()
        .map(|window| thd_n_db(window, TONE_HZ / SAMPLE_RATE).0)
        .collect();
    assert!(!levels.is_empty(), "nothing to analyse");
    levels.sort_by(f64::total_cmp);
    Profile {
        worst_db: levels[levels.len() - 1],
        median_db: levels[levels.len() / 2],
        glitched_windows: levels.iter().filter(|level| **level > GLITCH_DB).count(),
        windows: levels.len(),
    }
}

fn describe(profile: &Profile, path: &crate::status::PathStatus) -> String {
    format!(
        "THD+N median {:6.1} dB worst {:6.1} dB, {:3}/{} windows > -60 dB, \
         underruns {:3}, dropped {:5}",
        profile.median_db,
        profile.worst_db,
        profile.glitched_windows,
        profile.windows,
        path.underruns,
        path.overrun_frames
    )
}

const CLOCK_OFFSETS_PPM: [f64; 6] = [-500.0, -200.0, -50.0, 50.0, 200.0, 500.0];

#[test]
fn digital_silence_in_gives_exact_silence_out_even_at_the_highest_gain() {
    let mut rig = rig(crate::config::MAX_MONITOR_GAIN_DB);
    let captured = simulate(&mut rig, Scenario::fixed(5.0), |_| 250.0, |_| 0.0);
    assert!(
        rig.shared.monitor.snapshot().primed,
        "the monitor never played"
    );
    assert!(captured.monitor.iter().all(|sample| sample.to_bits() == 0));
    assert!(captured.cable.iter().all(|sample| sample.to_bits() == 0));
}

/// Worst THD+N accepted in any 100 ms window of a 997 Hz tone at the monitor. Before the capture
/// lead was taken into account, windows reached +3 dB (dropouts and ratio swings to 0.5 %).
const MAX_MONITOR_THD_N_DB: f64 = -40.0;
/// Clock change in the middle of a session, as when a device re-syncs its clock.
const CLOCK_STEP_AT_S: f64 = 30.0;
/// Simulated session length: long enough for drift to carry a burst across a request.
const SESSION_S: f64 = 60.0;

fn assert_clean_monitor(label: &str, capture_ppm: impl Fn(f64) -> f64) {
    let mut rig = rig(0.0);
    let captured = simulate(&mut rig, Scenario::fixed(SESSION_S), capture_ppm, sine);
    let path = rig.shared.monitor.snapshot();
    assert_eq!(path.underruns, 0, "underruns at {label}");
    assert_eq!(path.overrun_frames, 0, "dropped frames at {label}");
    let profile = thd_n_profile(&captured.monitor, WARM_UP_S);
    assert!(
        profile.worst_db < MAX_MONITOR_THD_N_DB,
        "worst THD+N {:.1} dB at {label}",
        profile.worst_db
    );
}

#[test]
fn the_monitor_never_drops_out_or_wobbles_whatever_the_clock_offset() {
    for ppm in CLOCK_OFFSETS_PPM {
        assert_clean_monitor(&format!("{ppm} ppm"), |_| ppm);
    }
}

#[test]
fn the_monitor_survives_a_clock_change_mid_session() {
    assert_clean_monitor("+300 -> -300 ppm", |t| {
        if t < CLOCK_STEP_AT_S { 300.0 } else { -300.0 }
    });
}

fn print_row(label: &str, scenario: Scenario, capture_ppm: impl Fn(f64) -> f64) {
    let mut rig = rig(0.0);
    let captured = simulate(&mut rig, scenario, capture_ppm, sine);
    let monitor = thd_n_profile(&captured.monitor, WARM_UP_S);
    let cable = thd_n_profile(&captured.cable, WARM_UP_S);
    println!(
        "{label} monitor: {}\n{:width$} cable:   {}",
        describe(&monitor, &rig.shared.monitor.snapshot()),
        "",
        describe(&cable, &rig.shared.cable.snapshot()),
        width = label.len(),
    );
}

#[test]
#[ignore = "measurement; run with --ignored --nocapture to print the table"]
fn print_thd_n_of_the_monitor_and_the_cable() {
    for uses_lead in [false, true] {
        for jitter_s in [0.0, BURST_JITTER_S] {
            println!("--- capture lead {uses_lead}, burst jitter {jitter_s} s");
            let scenario = Scenario {
                seconds: SESSION_S,
                jitter_s,
                monitor_uses_capture_lead: uses_lead,
            };
            for ppm in CLOCK_OFFSETS_PPM {
                print_row(&format!("{ppm:+6} ppm"), scenario, |_| ppm);
            }
            print_row("+300 -> -300 ppm at 30 s", scenario, |t| {
                if t < CLOCK_STEP_AT_S { 300.0 } else { -300.0 }
            });
        }
    }
}

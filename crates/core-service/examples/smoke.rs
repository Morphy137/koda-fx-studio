//! Hardware smoke test of `AudioService`: starts the engine with monitoring OFF (inaudible,
//! it only feeds the virtual cable), then checks the voice chain live:
//!
//! 1. waits for the cable path to prime and prints meters and latency with the default preset;
//! 2. applies every factory preset while running and requires the engine to stay `Running`, the
//!    cable to stay in `Exclusive` mode and no underrun to appear after priming;
//! 3. runs a short "learn silence" cycle on the noise gate;
//! 4. stops the engine.
//!
//! ```text
//! cargo run -p fs-core-service --example smoke
//! ```

use std::thread;
use std::time::{Duration, Instant};

use fs_audio_engine::{EngineState, StreamMode};
use fs_core_service::{AudioService, AudioSnapshot, ParamValue};

const PRIME_TIMEOUT: Duration = Duration::from_secs(5);
const POLL_INTERVAL: Duration = Duration::from_millis(100);
const DEFAULT_PRESET_WATCH: Duration = Duration::from_secs(3);
const PRESET_SETTLE: Duration = Duration::from_millis(800);
const GATE_LEARN_DURATION: Duration = Duration::from_millis(1_500);
const GATE_LEARN_READBACK: Duration = Duration::from_millis(400);

type Outcome = Result<(), Box<dyn std::error::Error>>;

fn main() -> Outcome {
    let mut service = AudioService::new();
    println!("devices: {}", service.list_devices()?.len());
    service.start()?;
    service.start()?; // idempotent

    let baseline_underruns = wait_until_primed(&mut service)?;
    println!("primed; underruns at priming: {baseline_underruns}");

    println!("-- default preset ({:?})", service.param_values().preset);
    let started = Instant::now();
    while started.elapsed() < DEFAULT_PRESET_WATCH {
        thread::sleep(Duration::from_secs(1));
        let snapshot = service.snapshot();
        print_snapshot("default", &snapshot);
        check_healthy(&snapshot, baseline_underruns)?;
    }

    for id in service.list_presets() {
        service.apply_preset(id)?;
        thread::sleep(PRESET_SETTLE);
        let snapshot = service.snapshot();
        print_snapshot(id, &snapshot);
        check_healthy(&snapshot, baseline_underruns)?;
        let applied = service.param_values();
        if applied.preset.as_deref() != Some(id) {
            return Err(format!("preset {id} not recorded: {:?}", applied.preset).into());
        }
        println!("   events: {:?}", service.drain_events());
    }

    learn_gate_silence(&mut service, baseline_underruns)?;

    service.apply_preset("natural")?;
    thread::sleep(PRESET_SETTLE);
    let snapshot = service.snapshot();
    print_snapshot("natural (final)", &snapshot);
    check_healthy(&snapshot, baseline_underruns)?;

    service.stop();
    service.stop();
    println!("stopped: running={}", service.is_running());
    Ok(())
}

/// Polls until the cable path is primed; returns its underrun count at that moment.
fn wait_until_primed(service: &mut AudioService) -> Result<u64, Box<dyn std::error::Error>> {
    let started = Instant::now();
    while started.elapsed() < PRIME_TIMEOUT {
        thread::sleep(POLL_INTERVAL);
        let snapshot = service.snapshot();
        if let Some(status) = &snapshot.engine
            && status.cable_path.primed
        {
            return Ok(status.cable_path.underruns);
        }
    }
    Err("the cable path did not prime in time".into())
}

fn learn_gate_silence(service: &mut AudioService, baseline_underruns: u64) -> Outcome {
    println!("-- gate learn silence (gaming preset, gate on)");
    service.apply_preset("gaming")?;
    thread::sleep(PRESET_SETTLE);
    let before = service.param_values().values["gate.threshold_db"].clone();
    service.start_gate_learning()?;
    thread::sleep(GATE_LEARN_DURATION);
    let learning = service.snapshot().meters.map(|meters| meters.gate.learning);
    service.finish_gate_learning()?;
    thread::sleep(GATE_LEARN_READBACK);
    let snapshot = service.snapshot();
    print_snapshot("after learning", &snapshot);
    let after = service.param_values();
    println!(
        "   learning flag while learning: {learning:?}; threshold {before:?} -> {:?}; params changed: {}",
        after.values["gate.threshold_db"],
        service.take_params_changed(),
    );
    if learning != Some(true) {
        return Err("the gate did not report learning".into());
    }
    if let Some(meters) = &snapshot.meters
        && meters.gate.learned_floor_db.is_none()
    {
        return Err("no noise floor was learned".into());
    }
    service.set_param("gate.enabled", ParamValue::Bool(false))?;
    check_healthy(&snapshot, baseline_underruns)
}

fn print_snapshot(label: &str, snapshot: &AudioSnapshot) {
    let status = snapshot.engine.as_ref();
    println!(
        "[{label}] state={:?} cable_mode={:?} input_peak={:.4} underruns={:?} cable_latency_ms={:?}",
        status.map(|s| s.state),
        status.and_then(|s| s.cable.as_ref()).map(|c| c.mode),
        status.map_or(0.0, |s| s.input.peak),
        status.map(|s| s.cable_path.underruns),
        status.and_then(|s| s.latency.cable_ms),
    );
    if let Some(meters) = &snapshot.meters {
        println!(
            "   chain latency: {} frames = {:.2} ms | gate open={} gr={:.1} dB level={:.1} dB floor={:?} | comp gr={:.2} dB | deesser gr={:.2} dB | limiter gr={:.2} dB | voice p={:.2} active={} | loudness momentary={:.1} LUFS short-term={:.1} LUFS",
            meters.latency_frames,
            meters.latency_ms,
            meters.gate.open,
            meters.gate.gain_reduction_db,
            meters.gate.level_db,
            meters.gate.learned_floor_db,
            meters.compressor.gain_reduction_db,
            meters.deesser.gain_reduction_db,
            meters.limiter.gain_reduction_db,
            meters.denoise.voice_probability,
            meters.denoise.active,
            meters.momentary_lufs,
            meters.short_term_lufs,
        );
    }
}

/// The engine must run, the cable must stay exclusive and no underrun may occur after priming.
fn check_healthy(snapshot: &AudioSnapshot, baseline_underruns: u64) -> Outcome {
    let status = snapshot.engine.as_ref().ok_or("no engine status")?;
    if status.state != EngineState::Running {
        return Err(format!("engine state is {:?}", status.state).into());
    }
    let cable = status.cable.as_ref().ok_or("no cable stream")?;
    if cable.mode != StreamMode::Exclusive {
        return Err(format!("cable mode is {:?}", cable.mode).into());
    }
    if status.cable_path.underruns != baseline_underruns {
        return Err(format!(
            "underruns grew from {baseline_underruns} to {}",
            status.cable_path.underruns
        )
        .into());
    }
    Ok(())
}

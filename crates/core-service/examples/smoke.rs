//! Hardware smoke test of `AudioService`: starts the engine with monitoring OFF (inaudible,
//! it only feeds the virtual cable), then checks the voice chain live:
//!
//! 1. waits for the cable path to prime and prints meters and latency with the default preset;
//! 2. applies every factory preset while running and requires the engine to stay `Running`, the
//!    cable to stay in `Exclusive` mode and no underrun to appear after priming;
//! 3. runs a short "learn silence" cycle on the noise gate;
//! 4. reorders the chain live, toggles the software mute and reads visualiser frames;
//! 5. round-trips settings, a user preset and an export/import through a temporary directory
//!    (never the real `%APPDATA%\KodaFX`);
//! 6. stops the engine.
//!
//! ```text
//! cargo run -p fs-core-service --example smoke
//! ```

use std::path::PathBuf;
use std::thread;
use std::time::{Duration, Instant};

use fs_audio_engine::{EngineState, StreamMode};
use fs_core_service::{AudioService, AudioSnapshot, ParamValue, PresetKind};

const PRIME_TIMEOUT: Duration = Duration::from_secs(5);
const POLL_INTERVAL: Duration = Duration::from_millis(100);
const DEFAULT_PRESET_WATCH: Duration = Duration::from_secs(3);
const PRESET_SETTLE: Duration = Duration::from_millis(800);
const GATE_LEARN_DURATION: Duration = Duration::from_millis(1_500);
const GATE_LEARN_READBACK: Duration = Duration::from_millis(400);
const MUTE_SETTLE: Duration = Duration::from_millis(300);
const VISUAL_WATCH: Duration = Duration::from_millis(700);
const VISUAL_POLL: Duration = Duration::from_millis(33);
const SPECTRUM_BANDS: usize = 48;

type Outcome = Result<(), Box<dyn std::error::Error>>;

fn main() -> Outcome {
    let mut service = AudioService::new();
    println!("devices: {}", AudioService::list_devices()?.len());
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
    reorder_live(&mut service, baseline_underruns)?;
    mute_live(&mut service, baseline_underruns)?;
    visualise_live(&mut service, baseline_underruns)?;
    preset_library_live(&mut service, baseline_underruns)?;

    service.apply_preset("natural")?;
    thread::sleep(PRESET_SETTLE);
    let snapshot = service.snapshot();
    print_snapshot("natural (final)", &snapshot);
    check_healthy(&snapshot, baseline_underruns)?;

    service.stop();
    service.stop();
    println!("stopped: running={}", service.is_running());
    persistence_round_trip()?;
    Ok(())
}

fn reorder_live(service: &mut AudioService, baseline_underruns: u64) -> Outcome {
    println!("-- live reorder");
    let default_order = service.chain_order();
    let latency_before = service.snapshot().meters.map(|m| m.latency_frames);
    let reversed: Vec<String> = default_order.iter().rev().cloned().collect();
    service.set_chain_order(&reversed)?;
    thread::sleep(PRESET_SETTLE);
    let snapshot = service.snapshot();
    print_snapshot("reversed", &snapshot);
    check_healthy(&snapshot, baseline_underruns)?;
    if snapshot.chain_order != reversed {
        return Err("the snapshot does not report the new order".into());
    }
    let latency_after = snapshot.meters.map(|m| m.latency_frames);
    if latency_before != latency_after {
        return Err(format!("latency changed: {latency_before:?} -> {latency_after:?}").into());
    }
    let invalid = service.set_chain_order(&reversed[1..]);
    println!(
        "   invalid order rejected: {:?}",
        invalid.map_err(|error| error.code())
    );
    service.set_chain_order(&default_order)?;
    thread::sleep(PRESET_SETTLE);
    check_healthy(&service.snapshot(), baseline_underruns)
}

fn mute_live(service: &mut AudioService, baseline_underruns: u64) -> Outcome {
    println!("-- software mute");
    service.set_muted(true);
    thread::sleep(MUTE_SETTLE);
    let snapshot = service.snapshot();
    print_snapshot("muted", &snapshot);
    if !snapshot.muted {
        return Err("the snapshot does not report the mute".into());
    }
    check_healthy(&snapshot, baseline_underruns)?;
    service.set_muted(false);
    thread::sleep(MUTE_SETTLE);
    let snapshot = service.snapshot();
    if snapshot.muted {
        return Err("the mute did not release".into());
    }
    check_healthy(&snapshot, baseline_underruns)
}

fn visualise_live(service: &mut AudioService, baseline_underruns: u64) -> Outcome {
    println!("-- visualiser");
    if service.take_visual_frame().is_some() {
        return Err("a frame was produced while the visualiser is off".into());
    }
    service.set_visualizer_enabled(true);
    let started = Instant::now();
    let (mut frames, mut buckets) = (0_usize, 0_usize);
    let mut loudest_db = f32::NEG_INFINITY;
    let mut last_dropped = None;
    while started.elapsed() < VISUAL_WATCH {
        thread::sleep(VISUAL_POLL);
        let Some(frame) = service.take_visual_frame() else {
            return Err("no visual frame while enabled".into());
        };
        if frame.input.spectrum.len() != SPECTRUM_BANDS
            || frame.output.spectrum.len() != SPECTRUM_BANDS
        {
            return Err("unexpected spectrum size".into());
        }
        frames += 1;
        buckets += frame.input.waveform.min.len();
        loudest_db = frame
            .input
            .spectrum
            .iter()
            .fold(loudest_db, |loudest, band| loudest.max(*band));
        last_dropped = Some(frame.dropped_samples);
    }
    println!(
        "   {frames} frames, {buckets} input buckets, loudest input band {loudest_db:.1} dBFS, dropped {last_dropped:?}"
    );
    if frames == 0 || buckets == 0 {
        return Err("the visualiser produced no data".into());
    }
    service.set_visualizer_enabled(false);
    thread::sleep(VISUAL_POLL * 3);
    if service.take_visual_frame().is_some() {
        return Err("a frame was produced after disabling".into());
    }
    check_healthy(&service.snapshot(), baseline_underruns)
}

fn preset_library_live(service: &mut AudioService, baseline_underruns: u64) -> Outcome {
    println!("-- preset library (service without a data directory)");
    match service.save_preset("Smoke") {
        Err(error) => println!("   saving without storage: {}", error.code()),
        Ok(_) => return Err("a preset was saved without a data directory".into()),
    }
    let factory = service
        .presets()
        .iter()
        .filter(|entry| entry.kind == PresetKind::Factory)
        .count();
    println!("   factory presets listed: {factory}");
    check_healthy(&service.snapshot(), baseline_underruns)
}

/// Saves settings and a user preset into a temporary directory and loads them back.
fn persistence_round_trip() -> Outcome {
    println!("-- persistence round trip");
    let dir: PathBuf = std::env::temp_dir().join(format!("fifine-smoke-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let reversed: Vec<String> = AudioService::new()
        .chain_order()
        .into_iter()
        .rev()
        .collect();
    {
        let (mut first, notices) = AudioService::open(&dir);
        if !notices.is_empty() {
            return Err(format!("unexpected notices: {notices:?}").into());
        }
        first.set_param("compressor.ratio", ParamValue::Float(6.5))?;
        first.set_chain_order(&reversed)?;
        let saved = first.save_preset("Smoke test")?;
        first.set_muted(true);
        first.flush()?;
        println!(
            "   saved preset {} and settings in {}",
            saved.id,
            dir.display()
        );
    }
    let (mut second, notices) = AudioService::open(&dir);
    let restored = second.param_values();
    let matches = notices.is_empty()
        && restored.values["compressor.ratio"] == ParamValue::Float(6.5)
        && restored.chain_order == reversed
        && restored.preset.as_deref() == Some("user:smoke-test")
        && !second.is_muted();
    if !matches {
        return Err(format!("round trip mismatch: {restored:?}").into());
    }
    second.apply_preset("natural")?;
    let applied = second.apply_preset("user:smoke-test")?;
    if applied.chain_order != reversed {
        return Err("the user preset did not restore its order".into());
    }
    let exported = dir.join("export").join("smoke.fspreset");
    second.export_preset("user:smoke-test", &exported)?;
    let imported = second.import_preset(&exported)?;
    println!("   export/import ok: {:?}", imported.name);
    let _ = std::fs::remove_dir_all(&dir);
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

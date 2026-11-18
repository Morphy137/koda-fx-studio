//! The post-chain mix: the processed voice plus an external stereo source (the soundboard).
//!
//! The voice chain is mono and ends where this module starts. The mix happens on the capture
//! thread, in the same callback, so it adds no latency to the voice: the stereo result then
//! travels through the same rings and drift compensators as the voice always did, which is what
//! keeps the source free of clock-drift glitches on both the cable and the monitor.
//!
//! Real-time rules for [`PostMixer::process`]: no allocation, no locks, no logging, no panics.

use std::sync::{Mutex, PoisonError};

use crate::config::db_to_linear;
use crate::format::ENGINE_SAMPLE_RATE;
use crate::gain::SmoothedGain;

/// Level where the safety stage starts to bend the signal (-1.9 dBFS). Everything below it
/// passes unchanged.
pub const SAFETY_KNEE: f32 = 0.8;
/// Shortest ducking attack or release accepted, in milliseconds.
pub const MIN_DUCK_TIME_MS: f32 = 1.0;
/// Longest ducking attack or release accepted, in milliseconds.
pub const MAX_DUCK_TIME_MS: f32 = 5_000.0;
/// Deepest ducking accepted, in decibels of reduction.
pub const MAX_DUCK_DEPTH_DB: f32 = 40.0;
/// Highest gain accepted for the source on the cable or the monitor (linear, +12 dB).
pub const MAX_SOURCE_GAIN: f32 = 4.0;

const DEFAULT_DUCK_DEPTH_DB: f32 = 12.0;
const DEFAULT_DUCK_ATTACK_MS: f32 = 20.0;
const DEFAULT_DUCK_RELEASE_MS: f32 = 400.0;
const MS_PER_SECOND: f32 = 1_000.0;
const UNITY_GAIN: f32 = 1.0;
/// The duck gain snaps to its target when this close, so it returns to exactly unity (the
/// voice is then bit-identical again) instead of approaching it forever.
const DUCK_SNAP: f64 = 1.0e-4;

/// A stereo source mixed after the voice chain. Implemented by the soundboard player.
pub trait PostChainSource: Send {
    /// Overwrites `out` with the next frames of the source and returns whether the source was
    /// sounding during this block. `false` means `out` holds silence and nothing is mixed.
    ///
    /// Called on the capture thread: it must not allocate, lock, block or free memory.
    fn render(&mut self, out: &mut [[f32; 2]]) -> bool;
}

/// Runtime controls of the post-chain mix, as the application states them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PostChainConfig {
    /// Linear gain of the source on the cable, in `0..=MAX_SOURCE_GAIN`.
    pub cable_gain: f32,
    /// Linear gain of the source on the monitor, in `0..=MAX_SOURCE_GAIN`.
    pub monitor_gain: f32,
    /// Whether the source is sent to the monitor. Independent of voice monitoring: the monitor
    /// stream opens while either is on.
    pub monitor_enabled: bool,
    pub duck_enabled: bool,
    /// Reduction of the voice while the source sounds, in `0..=MAX_DUCK_DEPTH_DB` decibels.
    pub duck_depth_db: f32,
    pub duck_attack_ms: f32,
    pub duck_release_ms: f32,
}

impl Default for PostChainConfig {
    fn default() -> Self {
        Self {
            cable_gain: 1.0,
            monitor_gain: 1.0,
            monitor_enabled: false,
            duck_enabled: false,
            duck_depth_db: DEFAULT_DUCK_DEPTH_DB,
            duck_attack_ms: DEFAULT_DUCK_ATTACK_MS,
            duck_release_ms: DEFAULT_DUCK_RELEASE_MS,
        }
    }
}

impl PostChainConfig {
    /// Clamps every value to its accepted range; a non-finite value becomes its default.
    pub fn sanitised(self) -> Self {
        let default = Self::default();
        let finite = |value: f32, fallback: f32, min: f32, max: f32| {
            if value.is_finite() {
                value.clamp(min, max)
            } else {
                fallback
            }
        };
        Self {
            cable_gain: finite(self.cable_gain, default.cable_gain, 0.0, MAX_SOURCE_GAIN),
            monitor_gain: finite(
                self.monitor_gain,
                default.monitor_gain,
                0.0,
                MAX_SOURCE_GAIN,
            ),
            duck_depth_db: finite(
                self.duck_depth_db,
                default.duck_depth_db,
                0.0,
                MAX_DUCK_DEPTH_DB,
            ),
            duck_attack_ms: finite(
                self.duck_attack_ms,
                default.duck_attack_ms,
                MIN_DUCK_TIME_MS,
                MAX_DUCK_TIME_MS,
            ),
            duck_release_ms: finite(
                self.duck_release_ms,
                default.duck_release_ms,
                MIN_DUCK_TIME_MS,
                MAX_DUCK_TIME_MS,
            ),
            ..self
        }
    }
}

/// Holds the external source between capture-thread sessions: the capture thread takes it when
/// it starts and puts it back when it ends, so the source survives reconnections. Only ever
/// touched while a session starts or stops, never from the audio loop.
#[derive(Default)]
pub struct PostSourceSlot {
    inner: Mutex<Option<Box<dyn PostChainSource>>>,
}

impl PostSourceSlot {
    pub fn put(&self, source: Box<dyn PostChainSource>) {
        *self.inner.lock().unwrap_or_else(PoisonError::into_inner) = Some(source);
    }

    pub fn take(&self) -> Option<Box<dyn PostChainSource>> {
        self.inner
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
    }
}

impl std::fmt::Debug for PostSourceSlot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PostSourceSlot")
    }
}

/// Ducking: while the source sounds, the voice is lowered.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DuckSettings {
    pub enabled: bool,
    /// Linear voice gain while the source sounds, in `0..=1`.
    pub gain: f32,
    /// Time constant of the descent to `gain`, in milliseconds.
    pub attack_ms: f32,
    /// Time constant of the return to unity, in milliseconds.
    pub release_ms: f32,
}

impl Default for DuckSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            gain: db_to_linear(-DEFAULT_DUCK_DEPTH_DB),
            attack_ms: DEFAULT_DUCK_ATTACK_MS,
            release_ms: DEFAULT_DUCK_RELEASE_MS,
        }
    }
}

/// Gains and ducking for one block, as linear factors.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PostMixSettings {
    /// Source gain on the cable.
    pub cable_source_gain: f32,
    /// Source gain on the monitor (zero when source monitoring is off).
    pub monitor_source_gain: f32,
    /// Voice gain on the monitor (zero when voice monitoring is off).
    pub monitor_voice_gain: f32,
    /// The source is silenced on the cable (the microphone is muted and the user chose to mute
    /// the soundboard with it). The change is a short fade, never a step.
    pub cable_source_muted: bool,
    pub duck: DuckSettings,
}

impl Default for PostMixSettings {
    fn default() -> Self {
        Self {
            cable_source_gain: 1.0,
            monitor_source_gain: 1.0,
            monitor_voice_gain: 1.0,
            cable_source_muted: false,
            duck: DuckSettings::default(),
        }
    }
}

/// Mixes the mono voice and an optional stereo source into stereo cable and monitor blocks.
pub struct PostMixer {
    source_frames: Vec<[f32; 2]>,
    /// Kept in `f64`: with a long release the per-sample step falls below the `f32` resolution
    /// near unity and an `f32` gain would stall short of it.
    duck_gain: f64,
    cable_source_gain: SmoothedGain,
    monitor_source_gain: SmoothedGain,
    monitor_voice_gain: SmoothedGain,
    cable_source_gate: SmoothedGain,
    settled: bool,
}

impl PostMixer {
    /// Preallocates for blocks of up to `max_block_frames` frames.
    pub fn new(max_block_frames: usize) -> Self {
        Self {
            source_frames: vec![[0.0; 2]; max_block_frames],
            duck_gain: 1.0,
            cable_source_gain: SmoothedGain::new(),
            monitor_source_gain: SmoothedGain::new(),
            monitor_voice_gain: SmoothedGain::new(),
            cable_source_gate: SmoothedGain::new(),
            settled: false,
        }
    }

    /// The current ducking gain (1.0 when the voice is not lowered).
    pub fn duck_gain(&self) -> f32 {
        self.duck_gain as f32
    }

    /// Mixes one block and returns the number of frames written (the shortest of the inputs and
    /// the capacity given to [`PostMixer::new`]).
    ///
    /// The cable gets `voice + source`, the monitor `voice * monitor_voice_gain + source *
    /// monitor_source_gain`; `monitor` is `None` while nothing listens to it. While the source
    /// is silent and the voice is not ducked, the cable frame is the voice sample unchanged on
    /// both channels (bit-identical, no stage touches it), and so is the monitor frame up to
    /// unity monitor gain. Otherwise every sum, and a boosted monitor voice, passes through the
    /// zero-latency safety stage, so it never exceeds full scale.
    pub fn process(
        &mut self,
        voice: &[f32],
        source: Option<&mut dyn PostChainSource>,
        settings: &PostMixSettings,
        cable: &mut [[f32; 2]],
        mut monitor: Option<&mut [[f32; 2]]>,
    ) -> usize {
        let mut frames = voice.len().min(cable.len()).min(self.source_frames.len());
        if let Some(monitor) = monitor.as_deref() {
            frames = frames.min(monitor.len());
        }
        let Some(source_frames) = self.source_frames.get_mut(..frames) else {
            return 0;
        };
        let active = source.is_some_and(|source| source.render(source_frames));
        if !self.settled {
            self.cable_source_gain.jump_to(settings.cable_source_gain);
            self.monitor_source_gain
                .jump_to(settings.monitor_source_gain);
            self.monitor_voice_gain.jump_to(settings.monitor_voice_gain);
            self.cable_source_gate
                .jump_to(source_gate_target(settings.cable_source_muted));
            self.settled = true;
        }
        let duck = &settings.duck;
        let gate_target = source_gate_target(settings.cable_source_muted);
        // A source that is silenced on the cable does not lower the voice either.
        let duck_target = if active && duck.enabled && !settings.cable_source_muted {
            f64::from(sanitised_unit(duck.gain))
        } else {
            1.0
        };
        let attack = time_constant_coefficient(duck.attack_ms);
        let release = time_constant_coefficient(duck.release_ms);

        for (index, (&voice_sample, source_frame)) in voice
            .iter()
            .zip(source_frames.iter())
            .take(frames)
            .enumerate()
        {
            let coefficient = if duck_target < self.duck_gain {
                attack
            } else {
                release
            };
            self.duck_gain += (duck_target - self.duck_gain) * coefficient;
            if (duck_target - self.duck_gain).abs() < DUCK_SNAP {
                self.duck_gain = duck_target;
            }
            let ducked = voice_sample * self.duck_gain as f32;
            let mixing = active || self.duck_gain != 1.0;
            let [source_left, source_right] = if active { *source_frame } else { [0.0; 2] };

            let cable_gain = self.cable_source_gain.advance(settings.cable_source_gain)
                * self.cable_source_gate.advance(gate_target);
            if let Some(slot) = cable.get_mut(index) {
                *slot = if mixing {
                    [
                        safety_stage(ducked + source_left * cable_gain),
                        safety_stage(ducked + source_right * cable_gain),
                    ]
                } else {
                    [voice_sample, voice_sample]
                };
            }

            let Some(monitor) = monitor.as_deref_mut() else {
                continue;
            };
            let voice_gain = self.monitor_voice_gain.advance(settings.monitor_voice_gain);
            let source_gain = self
                .monitor_source_gain
                .advance(settings.monitor_source_gain);
            let monitored_voice = ducked * voice_gain;
            if let Some(slot) = monitor.get_mut(index) {
                *slot = if mixing {
                    [
                        safety_stage(monitored_voice + source_left * source_gain),
                        safety_stage(monitored_voice + source_right * source_gain),
                    ]
                } else if voice_gain > UNITY_GAIN {
                    // A monitor boost lifts the limited voice past full scale; the device
                    // conversion would hard-clip it.
                    let bounded = safety_stage(monitored_voice);
                    [bounded, bounded]
                } else {
                    [monitored_voice, monitored_voice]
                };
            }
        }
        frames
    }
}

/// The zero-latency safety stage on a sum: identity up to [`SAFETY_KNEE`], then a smooth bend
/// that approaches full scale without ever exceeding it. NaN becomes silence.
///
/// A lookahead limiter would add latency to the voice; a hard clip would put harsh aliasing
/// distortion on every peak. This tanh knee has the first derivative of the identity at the
/// knee, so it is inaudible until two loud signals actually collide.
pub fn safety_stage(sample: f32) -> f32 {
    let magnitude = sample.abs();
    if magnitude <= SAFETY_KNEE {
        return sample;
    }
    if sample.is_nan() {
        return 0.0;
    }
    let headroom = 1.0 - SAFETY_KNEE;
    let bent = SAFETY_KNEE + headroom * ((magnitude - SAFETY_KNEE) / headroom).tanh();
    bent.min(1.0).copysign(sample)
}

fn source_gate_target(muted: bool) -> f32 {
    if muted { 0.0 } else { UNITY_GAIN }
}

fn sanitised_unit(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        1.0
    }
}

fn time_constant_coefficient(milliseconds: f32) -> f64 {
    let milliseconds = if milliseconds.is_finite() {
        milliseconds.clamp(MIN_DUCK_TIME_MS, MAX_DUCK_TIME_MS)
    } else {
        MIN_DUCK_TIME_MS
    };
    let samples =
        f64::from(milliseconds) / f64::from(MS_PER_SECOND) * f64::from(ENGINE_SAMPLE_RATE);
    1.0 - (-1.0 / samples).exp()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_safety_stage_is_the_identity_below_the_knee() {
        for step in 0..=80 {
            let value = step as f32 / 100.0;
            assert_eq!(safety_stage(value), value);
            assert_eq!(safety_stage(-value), -value);
        }
    }

    #[test]
    fn the_safety_stage_never_exceeds_full_scale_and_keeps_order() {
        let mut previous = safety_stage(0.0);
        for step in 1..=20_000 {
            let value = step as f32 * 0.001;
            let shaped = safety_stage(value);
            assert!(shaped <= 1.0, "{value} -> {shaped}");
            assert!(shaped >= previous, "not monotonic at {value}");
            assert_eq!(safety_stage(-value), -shaped);
            previous = shaped;
        }
        assert_eq!(safety_stage(f32::INFINITY), 1.0);
        assert_eq!(safety_stage(f32::NEG_INFINITY), -1.0);
        assert_eq!(safety_stage(f32::NAN), 0.0);
    }

    #[test]
    fn the_safety_stage_is_continuous_at_the_knee() {
        let below = safety_stage(SAFETY_KNEE);
        let above = safety_stage(SAFETY_KNEE + 1.0e-4);
        assert!((above - below - 1.0e-4).abs() < 1.0e-6);
    }

    #[test]
    fn the_default_duck_is_off() {
        assert!(!DuckSettings::default().enabled);
        assert!((DuckSettings::default().gain - 0.251_188_6).abs() < 1.0e-5);
    }
}

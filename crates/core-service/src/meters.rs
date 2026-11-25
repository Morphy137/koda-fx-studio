//! Metering of the voice chain, read from the lock-free handles the processors publish to.
//!
//! Reading is a handful of relaxed atomic loads, cheap enough for the ~30 Hz publisher.

use fs_audio_engine::ENGINE_SAMPLE_RATE;
use fs_denoise_hq::{EngineControl, HqStatus};
use fs_dsp::compressor::CompressorParams;
use fs_dsp::deesser::DeEsserParams;
use fs_dsp::denoise::DenoiserParams;
use fs_dsp::gate::NoiseGateParams;
use fs_dsp::limiter::LimiterParams;
use fs_dsp::loudness::LoudnessReader;
use fs_echo_cancel::EchoCancelParams;
use serde::Serialize;

const MILLISECONDS_PER_SECOND: f32 = 1_000.0;

/// Gain reduction of a dynamics processor, in positive dB (0 = idle).
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct GainReductionMeter {
    pub gain_reduction_db: f32,
}

/// State of the noise gate.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct GateMeter {
    /// Attenuation currently applied, positive dB (0 = fully open).
    pub gain_reduction_db: f32,
    pub open: bool,
    /// Detector level in dBFS.
    pub level_db: f32,
    /// Noise floor of the last "learn silence" run, in dBFS.
    pub learned_floor_db: Option<f32>,
    /// True between the start and the end of a learning run.
    pub learning: bool,
}

/// State of the noise suppressor.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct DenoiseMeter {
    /// Probability (`0..=1`) that the current frame holds a voice.
    pub voice_probability: f32,
    /// False while the suppressor is a plain pass-through (unsupported sample rate).
    pub active: bool,
    /// Where the high-quality engine's model is: `idle` (never requested), `loading`, `ready`
    /// or `failed`. A requested engine switch completes once it is `ready`.
    pub hq_status: &'static str,
}

/// State of the echo canceller.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct EchoCancelMeter {
    /// `cancelling` (the PC plays something and it is being removed), `idle` (the PC is silent),
    /// `no_reference` (the loopback of what the PC plays is not available) or `unsupported`.
    pub state: &'static str,
    /// Echo return loss enhancement reported by AEC3, in dB, once it has an estimate.
    pub erle_db: Option<f32>,
    /// Estimated delay of the echo path, in ms, once it has an estimate.
    pub delay_ms: Option<f32>,
}

/// Everything the UI shows about the chain besides the engine levels.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ChainMeters {
    pub echo_cancel: EchoCancelMeter,
    pub gate: GateMeter,
    pub compressor: GainReductionMeter,
    pub deesser: GainReductionMeter,
    pub limiter: GainReductionMeter,
    pub denoise: DenoiseMeter,
    /// Momentary loudness (400 ms) of the chain output in LUFS; -70 means silence.
    pub momentary_lufs: f32,
    /// Short-term loudness (3 s) of the chain output in LUFS; -70 means silence.
    pub short_term_lufs: f32,
    /// Total latency of the enabled modules.
    pub latency_frames: usize,
    pub latency_ms: f32,
}

/// The processors' status handles.
pub(crate) struct MeterSources {
    pub(crate) echo_cancel: EchoCancelParams,
    pub(crate) gate: NoiseGateParams,
    pub(crate) denoiser: DenoiserParams,
    pub(crate) denoise_engine: EngineControl,
    pub(crate) compressor: CompressorParams,
    pub(crate) deesser: DeEsserParams,
    pub(crate) limiter: LimiterParams,
    pub(crate) loudness: LoudnessReader,
}

impl MeterSources {
    pub(crate) fn read(&self, latency_frames: usize) -> ChainMeters {
        ChainMeters {
            echo_cancel: EchoCancelMeter {
                state: self.echo_cancel.state().id(),
                erle_db: self.echo_cancel.erle_db(),
                delay_ms: self.echo_cancel.delay_ms(),
            },
            gate: GateMeter {
                gain_reduction_db: self.gate.gain_reduction_db(),
                open: self.gate.is_open(),
                level_db: self.gate.level_db(),
                learned_floor_db: self.gate.learned_floor_db(),
                learning: self.gate.learn.get(),
            },
            compressor: GainReductionMeter {
                gain_reduction_db: self.compressor.gain_reduction_db(),
            },
            deesser: GainReductionMeter {
                gain_reduction_db: self.deesser.gain_reduction_db(),
            },
            limiter: GainReductionMeter {
                gain_reduction_db: self.limiter.gain_reduction_db(),
            },
            denoise: DenoiseMeter {
                voice_probability: self.denoiser.voice_probability(),
                active: self.denoiser.is_active(),
                hq_status: hq_status_id(self.denoise_engine.hq_status()),
            },
            momentary_lufs: self.loudness.momentary_lufs(),
            short_term_lufs: self.loudness.short_term_lufs(),
            latency_frames,
            latency_ms: frames_to_ms(latency_frames),
        }
    }
}

fn hq_status_id(status: HqStatus) -> &'static str {
    match status {
        HqStatus::Idle => "idle",
        HqStatus::Loading => "loading",
        HqStatus::Ready => "ready",
        HqStatus::Failed => "failed",
    }
}

/// Converts frames at the engine sample rate to milliseconds.
pub fn frames_to_ms(frames: usize) -> f32 {
    frames as f32 * MILLISECONDS_PER_SECOND / ENGINE_SAMPLE_RATE as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_convert_at_the_engine_rate() {
        let one_second = ENGINE_SAMPLE_RATE as usize;
        assert!((frames_to_ms(one_second) - MILLISECONDS_PER_SECOND).abs() < 1e-3);
        assert_eq!(frames_to_ms(0), 0.0);
    }
}

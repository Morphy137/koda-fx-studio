//! The default processing chain and the handles that control it while the engine runs.
//!
//! Phase 2 adds processors here: give each a [`ProcessorId`] constant, insert it in
//! [`build_default_chain`] and keep its parameter handles in [`ChainHandles`].

use fs_audio_engine::ENGINE_SAMPLE_RATE;
use fs_dsp::chain::{ChainController, ChainError, ProcessorChain, ProcessorId};
use fs_dsp::gain::GainProcessor;
use fs_dsp::param::FloatParam;
use fs_dsp::processor::ProcessSpec;

use crate::settings::AudioSettings;

/// Identifier of the input gain stage.
pub const INPUT_GAIN_ID: ProcessorId = ProcessorId(1);

/// Initial block size; the engine re-prepares the chain with the real one.
const INITIAL_BLOCK_FRAMES: usize = 480;
/// The voice chain is mono.
const VOICE_CHAIN_CHANNELS: usize = 1;

/// Control-side handles of a chain that was handed to the engine.
pub struct ChainHandles {
    pub controller: ChainController,
    pub input_gain: FloatParam,
}

/// Builds the chain the engine will run, with parameters initialised from `settings`.
pub fn build_default_chain(
    settings: &AudioSettings,
) -> Result<(ProcessorChain, ChainHandles), ChainError> {
    let spec = ProcessSpec {
        sample_rate: ENGINE_SAMPLE_RATE as f32,
        max_block_frames: INITIAL_BLOCK_FRAMES,
        channels: VOICE_CHAIN_CHANNELS,
    };
    let (chain, mut controller) = ProcessorChain::new(spec);

    let input_gain = GainProcessor::new(settings.input_gain_db);
    let input_gain_param = input_gain.gain_param();
    controller.insert(INPUT_GAIN_ID, 0, Box::new(input_gain))?;

    Ok((
        chain,
        ChainHandles {
            controller,
            input_gain: input_gain_param,
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use fs_dsp::processor::{AudioBuffer, Processor};

    const BLOCKS: usize = 20;
    const TOLERANCE: f32 = 1e-3;

    fn last_sample_after_blocks(chain: &mut ProcessorChain) -> f32 {
        let mut buffer = AudioBuffer::new(VOICE_CHAIN_CHANNELS, INITIAL_BLOCK_FRAMES);
        for _ in 0..BLOCKS {
            buffer.set_frames(INITIAL_BLOCK_FRAMES);
            buffer.channel_mut(0).fill(1.0);
            chain.process(&mut buffer);
        }
        buffer.channel(0)[INITIAL_BLOCK_FRAMES - 1]
    }

    #[test]
    fn default_chain_is_unity_at_zero_db() {
        let (mut chain, _handles) = build_default_chain(&AudioSettings::default()).unwrap();
        assert!((last_sample_after_blocks(&mut chain) - 1.0).abs() < TOLERANCE);
    }

    #[test]
    fn gain_parameter_changes_the_output() {
        let (mut chain, handles) = build_default_chain(&AudioSettings::default()).unwrap();
        last_sample_after_blocks(&mut chain);
        handles.input_gain.set(-20.0);
        assert!((last_sample_after_blocks(&mut chain) - 0.1).abs() < TOLERANCE);
    }

    #[test]
    fn initial_gain_comes_from_the_settings() {
        let settings = AudioSettings {
            input_gain_db: -20.0,
            ..AudioSettings::default()
        };
        let (mut chain, _handles) = build_default_chain(&settings).unwrap();
        assert!((last_sample_after_blocks(&mut chain) - 0.1).abs() < TOLERANCE);
    }
}

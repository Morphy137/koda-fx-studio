//! Allocation-free mixing primitive for an external stereo source.
//!
//! This primitive is not connected to the WASAPI streams; an integration must arrange delivery
//! of stereo frames to both independent render clocks and call it after the voice chain.

/// Per-block linear gains and routing for [`mix_post_chain`].
#[derive(Clone, Copy, Debug)]
pub struct PostChainMix {
    /// Extra-source gain for the cable output.
    pub cable_extra_gain: f32,
    /// Extra-source gain for the monitor output.
    pub monitor_extra_gain: f32,
    /// Voice multiplier on frames with a nonzero extra source, in the range 0..=1.
    pub voice_duck_gain: f32,
    /// Whether the monitor receives voice.
    pub monitor_voice: bool,
    /// Whether the monitor receives the extra source. Defaults to false.
    pub monitor_extra: bool,
}

impl Default for PostChainMix {
    fn default() -> Self {
        Self {
            cable_extra_gain: 1.0,
            monitor_extra_gain: 1.0,
            voice_duck_gain: 1.0,
            monitor_voice: false,
            monitor_extra: false,
        }
    }
}

/// Mixes mono voice and stereo extra audio into stereo destination buffers.
///
/// Only the shortest of the four slices is processed; remaining destination frames are untouched.
/// A frame with two zero extra samples leaves the voice bits unchanged. This function has no
/// allocation, locks, or I/O. Gains must be finite and nonnegative; invalid gains become zero.
pub fn mix_post_chain(
    voice: &[f32],
    extra: &[[f32; 2]],
    cable: &mut [[f32; 2]],
    monitor: &mut [[f32; 2]],
    settings: PostChainMix,
) {
    let cable_gain = gain(settings.cable_extra_gain);
    let monitor_gain = gain(settings.monitor_extra_gain);
    let duck = gain(settings.voice_duck_gain).min(1.0);
    for (((&v, &s), c), m) in voice
        .iter()
        .zip(extra)
        .zip(cable.iter_mut())
        .zip(monitor.iter_mut())
    {
        if s[0] == 0.0 && s[1] == 0.0 {
            *c = [v, v];
            *m = if settings.monitor_voice {
                [v, v]
            } else {
                [0.0; 2]
            };
            continue;
        }
        let ducked = v * duck;
        *c = [
            clip(ducked + s[0] * cable_gain),
            clip(ducked + s[1] * cable_gain),
        ];
        let mv = if settings.monitor_voice { ducked } else { 0.0 };
        *m = if settings.monitor_extra {
            [
                clip(mv + s[0] * monitor_gain),
                clip(mv + s[1] * monitor_gain),
            ]
        } else if settings.monitor_voice {
            [v, v]
        } else {
            [0.0; 2]
        };
    }
}

fn gain(value: f32) -> f32 {
    if value.is_finite() && value >= 0.0 {
        value
    } else {
        0.0
    }
}

fn clip(value: f32) -> f32 {
    if value.is_nan() {
        0.0
    } else {
        value.clamp(-1.0, 1.0)
    }
}

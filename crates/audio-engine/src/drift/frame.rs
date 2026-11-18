//! The unit the drift compensator moves: one mono sample or one stereo frame.

use super::hermite::{HISTORY_LEN, interpolate};

/// A frame of audio the drift path can interpolate, channel by channel with one shared phase.
pub trait Frame: Copy {
    /// The frame of digital silence.
    const SILENCE: Self;

    /// Interpolates between `history[1]` and `history[2]` at `fraction` in `[0, 1)`.
    fn interpolate(history: &[Self; HISTORY_LEN], fraction: f32) -> Self;
}

impl Frame for f32 {
    const SILENCE: Self = 0.0;

    fn interpolate(history: &[Self; HISTORY_LEN], fraction: f32) -> Self {
        interpolate(history, fraction)
    }
}

impl Frame for [f32; 2] {
    const SILENCE: Self = [0.0; 2];

    fn interpolate(history: &[Self; HISTORY_LEN], fraction: f32) -> Self {
        std::array::from_fn(|channel| interpolate(&history.map(|frame| frame[channel]), fraction))
    }
}

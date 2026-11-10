//! Real-time safe interleaved channel-count conversion (no allocation, no panics on valid input).

/// Converts interleaved `input` (`input_channels` per frame) into interleaved `output`
/// (`output_channels` per frame) and returns the number of frames written.
///
/// Rules:
/// - same count: copy;
/// - fewer input channels than output (including mono): input channels are repeated cyclically,
///   so mono is duplicated on every output channel;
/// - more input channels than output: each output channel averages the input channels mapped to
///   it (`input_index % output_channels`); mono output is the average of all input channels.
///
/// The frame count is limited by whichever slice is shorter; channel counts of zero give zero frames.
pub fn convert_channels(
    input: &[f32],
    input_channels: usize,
    output: &mut [f32],
    output_channels: usize,
) -> usize {
    if input_channels == 0 || output_channels == 0 {
        return 0;
    }
    let frames = (input.len() / input_channels).min(output.len() / output_channels);
    let input_frames = input.chunks_exact(input_channels);
    let output_frames = output.chunks_exact_mut(output_channels);

    for (input_frame, output_frame) in input_frames.zip(output_frames).take(frames) {
        convert_frame(input_frame, output_frame);
    }
    frames
}

fn convert_frame(input: &[f32], output: &mut [f32]) {
    let input_channels = input.len();
    let output_channels = output.len();

    if input_channels == output_channels {
        output.copy_from_slice(input);
    } else if input_channels < output_channels {
        for (channel, sample) in output.iter_mut().enumerate() {
            *sample = input[channel % input_channels];
        }
    } else {
        downmix_frame(input, output);
    }
}

fn downmix_frame(input: &[f32], output: &mut [f32]) {
    let output_channels = output.len();
    output.fill(0.0);
    for (channel, sample) in input.iter().enumerate() {
        output[channel % output_channels] += *sample;
    }
    for (channel, sample) in output.iter_mut().enumerate() {
        let contributors = (input.len() - channel).div_ceil(output_channels);
        *sample /= contributors as f32;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_when_channel_counts_match() {
        let input = [0.1, 0.2, 0.3, 0.4];
        let mut output = [0.0; 4];
        assert_eq!(convert_channels(&input, 2, &mut output, 2), 2);
        assert_eq!(output, input);
    }

    #[test]
    fn duplicates_mono_to_stereo() {
        let input = [0.5, -0.5, 0.25];
        let mut output = [0.0; 6];
        assert_eq!(convert_channels(&input, 1, &mut output, 2), 3);
        assert_eq!(output, [0.5, 0.5, -0.5, -0.5, 0.25, 0.25]);
    }

    #[test]
    fn averages_stereo_to_mono() {
        let input = [1.0, 0.0, 0.5, -0.5];
        let mut output = [9.0; 2];
        assert_eq!(convert_channels(&input, 2, &mut output, 1), 2);
        assert_eq!(output, [0.5, 0.0]);
    }

    #[test]
    fn downmixes_surround_to_stereo_by_averaging_mapped_channels() {
        let input = [1.0, 0.0, 0.5, 0.5];
        let mut output = [0.0; 2];
        assert_eq!(convert_channels(&input, 4, &mut output, 2), 1);
        assert_eq!(output, [0.75, 0.25]);
    }

    #[test]
    fn downmixes_uneven_channel_counts() {
        let input = [0.3, 0.6, 0.9];
        let mut output = [0.0; 2];
        assert_eq!(convert_channels(&input, 3, &mut output, 2), 1);
        assert!((output[0] - 0.6).abs() < 1e-6);
        assert!((output[1] - 0.6).abs() < 1e-6);
    }

    #[test]
    fn repeats_channels_cyclically_when_upmixing() {
        let input = [0.1, 0.2];
        let mut output = [0.0; 4];
        assert_eq!(convert_channels(&input, 2, &mut output, 4), 1);
        assert_eq!(output, [0.1, 0.2, 0.1, 0.2]);
    }

    #[test]
    fn limits_frames_to_the_shorter_slice() {
        let input = [1.0, 2.0, 3.0, 4.0];
        let mut output = [0.0; 2];
        assert_eq!(convert_channels(&input, 1, &mut output, 1), 2);
        assert_eq!(output, [1.0, 2.0]);
    }

    #[test]
    fn zero_channels_give_zero_frames() {
        let mut output = [0.0; 2];
        assert_eq!(convert_channels(&[1.0], 0, &mut output, 2), 0);
        assert_eq!(convert_channels(&[1.0], 1, &mut output, 0), 0);
    }
}

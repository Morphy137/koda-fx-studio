//! Real-time safe conversion of stereo `f32` audio into the interleaved byte layout of a device.

use crate::status::SampleFormat;

const I16_FULL_SCALE: f32 = 32_767.0;
const I24_FULL_SCALE: f32 = 8_388_607.0;
/// Largest sample size handled, used for the stack scratch of one encoded sample.
const MAX_BYTES_PER_SAMPLE: usize = 4;

/// Replaces NaN by silence and limits the sample to the legal range.
fn sanitise(sample: f32) -> f32 {
    if sample.is_nan() {
        0.0
    } else {
        sample.clamp(-1.0, 1.0)
    }
}

pub fn f32_to_i16(sample: f32) -> i16 {
    (sanitise(sample) * I16_FULL_SCALE).round() as i16
}

/// 24-bit signed value held in an `i32` (range -8388607 to 8388607).
pub fn f32_to_i24(sample: f32) -> i32 {
    (sanitise(sample) * I24_FULL_SCALE).round() as i32
}

/// Little-endian bytes of one sample; only the first `bytes_per_sample` bytes are meaningful.
fn encode_sample(format: SampleFormat, sample: f32) -> [u8; MAX_BYTES_PER_SAMPLE] {
    let mut bytes = [0u8; MAX_BYTES_PER_SAMPLE];
    match format {
        SampleFormat::Float32 => bytes.copy_from_slice(&sanitise(sample).to_le_bytes()),
        SampleFormat::Pcm24Packed => {
            let wide = f32_to_i24(sample).to_le_bytes();
            bytes[..3].copy_from_slice(&wide[..3]);
        }
        SampleFormat::Pcm16 => bytes[..2].copy_from_slice(&f32_to_i16(sample).to_le_bytes()),
    }
    bytes
}

/// Bytes of one interleaved frame.
pub fn bytes_per_frame(format: SampleFormat, channels: usize) -> usize {
    format.bytes_per_sample() * channels
}

/// Writes stereo frames into `destination` as interleaved device frames.
///
/// Channel 0 carries the left sample and channel 1 the right one (front left and right in every
/// standard channel mask); a mono device gets their mean (identical channels survive bit for
/// bit). Any further channel (centre, LFE, surrounds) is silent: the voice stays on the front
/// pair instead of being smeared over a subwoofer or rear speakers. Returns the
/// number of frames written. Bytes of `destination` beyond the written frames are zeroed
/// (silence in every supported format). Never allocates and never panics.
pub fn write_stereo_as_frames(
    format: SampleFormat,
    channels: usize,
    stereo: &[[f32; 2]],
    destination: &mut [u8],
) -> usize {
    let sample_bytes = format.bytes_per_sample();
    let frame_bytes = bytes_per_frame(format, channels);
    if frame_bytes == 0 {
        destination.fill(0);
        return 0;
    }

    let mut frames = 0;
    for (&[left, right], frame) in stereo.iter().zip(destination.chunks_exact_mut(frame_bytes)) {
        let mean = (left + right) * 0.5;
        for (channel, slot) in frame.chunks_exact_mut(sample_bytes).enumerate() {
            let sample = match (channels, channel) {
                (1, _) => mean,
                (_, 0) => left,
                (_, 1) => right,
                _ => 0.0,
            };
            let encoded = encode_sample(format, sample);
            slot.copy_from_slice(&encoded[..sample_bytes]);
        }
        frames += 1;
    }
    if let Some(tail) = destination.get_mut(frames * frame_bytes..) {
        tail.fill(0);
    }
    frames
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stereo_pcm24_preserves_distinct_channels_and_zeros_tail() {
        let mut bytes = [0xAA; 13];
        let frames = write_stereo_as_frames(
            SampleFormat::Pcm24Packed,
            2,
            &[[1.0, -1.0], [0.0, 0.5]],
            &mut bytes,
        );
        assert_eq!(frames, 2);
        assert_eq!(
            bytes,
            [0xff, 0xff, 0x7f, 0x01, 0x00, 0x80, 0, 0, 0, 0, 0, 0x40, 0]
        );
    }

    #[test]
    fn pcm16_conversion_clamps_and_rounds() {
        assert_eq!(f32_to_i16(0.0), 0);
        assert_eq!(f32_to_i16(1.0), 32_767);
        assert_eq!(f32_to_i16(-1.0), -32_767);
        assert_eq!(f32_to_i16(2.5), 32_767);
        assert_eq!(f32_to_i16(-7.0), -32_767);
        assert_eq!(f32_to_i16(0.5), 16_384);
        assert_eq!(f32_to_i16(f32::NAN), 0);
        assert_eq!(f32_to_i16(f32::INFINITY), 32_767);
    }

    #[test]
    fn pcm24_conversion_clamps_and_rounds() {
        assert_eq!(f32_to_i24(0.0), 0);
        assert_eq!(f32_to_i24(1.0), 8_388_607);
        assert_eq!(f32_to_i24(-1.0), -8_388_607);
        assert_eq!(f32_to_i24(10.0), 8_388_607);
        assert_eq!(f32_to_i24(f32::NEG_INFINITY), -8_388_607);
        assert_eq!(f32_to_i24(f32::NAN), 0);
    }

    #[test]
    fn identical_channels_are_written_unchanged_in_pcm16() {
        let mut bytes = [0xAAu8; 8];
        let frames = write_stereo_as_frames(
            SampleFormat::Pcm16,
            2,
            &[[1.0, 1.0], [-1.0, -1.0]],
            &mut bytes,
        );
        assert_eq!(frames, 2);
        let positive = 32_767i16.to_le_bytes();
        let negative = (-32_767i16).to_le_bytes();
        assert_eq!(
            bytes,
            [
                positive[0],
                positive[1],
                positive[0],
                positive[1],
                negative[0],
                negative[1],
                negative[0],
                negative[1]
            ]
        );
    }

    #[test]
    fn pcm24_packed_uses_three_bytes_per_sample() {
        let mut bytes = [0u8; 6];
        write_stereo_as_frames(SampleFormat::Pcm24Packed, 2, &[[1.0, 1.0]], &mut bytes);
        // 8_388_607 = 0x7FFFFF little endian.
        assert_eq!(bytes, [0xFF, 0xFF, 0x7F, 0xFF, 0xFF, 0x7F]);

        let mut negative = [0u8; 3];
        write_stereo_as_frames(SampleFormat::Pcm24Packed, 1, &[[-1.0, -1.0]], &mut negative);
        // -8_388_607 = 0xFF800001 as i32, low three bytes 0x800001.
        assert_eq!(negative, [0x01, 0x00, 0x80]);
    }

    #[test]
    fn a_mono_device_gets_the_mean_of_both_channels() {
        let mut bytes = [0u8; 8];
        write_stereo_as_frames(
            SampleFormat::Float32,
            1,
            &[[1.0, 0.0], [0.25, 0.25]],
            &mut bytes,
        );
        assert_eq!(&bytes[..4], &0.5f32.to_le_bytes());
        assert_eq!(&bytes[4..], &0.25f32.to_le_bytes());
    }

    #[test]
    fn extra_channels_of_a_wide_device_are_silent() {
        let mut bytes = [0xAAu8; 24];
        write_stereo_as_frames(SampleFormat::Float32, 6, &[[1.0, 0.5]], &mut bytes);
        assert_eq!(&bytes[..4], &1.0f32.to_le_bytes());
        assert_eq!(&bytes[4..8], &0.5f32.to_le_bytes());
        assert!(bytes[8..].iter().all(|&byte| byte == 0));
    }

    #[test]
    fn float_output_is_clamped_and_sanitised_per_channel() {
        let mut bytes = [0u8; 16];
        write_stereo_as_frames(
            SampleFormat::Float32,
            2,
            &[[3.0, f32::NAN], [-9.0, 0.5]],
            &mut bytes,
        );
        assert_eq!(&bytes[..4], &1.0f32.to_le_bytes());
        assert_eq!(&bytes[4..8], &0.0f32.to_le_bytes());
        assert_eq!(&bytes[8..12], &(-1.0f32).to_le_bytes());
        assert_eq!(&bytes[12..], &0.5f32.to_le_bytes());
    }

    #[test]
    fn missing_input_is_padded_with_silence() {
        let mut bytes = [0xFFu8; 12];
        let frames = write_stereo_as_frames(SampleFormat::Pcm16, 2, &[[1.0, 1.0]], &mut bytes);
        assert_eq!(frames, 1);
        assert!(bytes[4..].iter().all(|byte| *byte == 0));
    }

    #[test]
    fn extra_input_is_ignored() {
        let mut bytes = [0u8; 4];
        let frames = write_stereo_as_frames(
            SampleFormat::Pcm16,
            2,
            &[[0.5, 0.5], [0.5, 0.5], [0.5, 0.5]],
            &mut bytes,
        );
        assert_eq!(frames, 1);
    }

    #[test]
    fn zero_channels_writes_silence() {
        let mut bytes = [0xFFu8; 4];
        assert_eq!(
            write_stereo_as_frames(SampleFormat::Pcm16, 0, &[[1.0, 1.0]], &mut bytes),
            0
        );
        assert_eq!(bytes, [0; 4]);
    }

    #[test]
    fn frame_size_depends_on_format_and_channels() {
        assert_eq!(bytes_per_frame(SampleFormat::Pcm24Packed, 2), 6);
        assert_eq!(bytes_per_frame(SampleFormat::Float32, 2), 8);
        assert_eq!(bytes_per_frame(SampleFormat::Pcm16, 1), 2);
    }
}

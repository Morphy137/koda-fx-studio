//! Real-time safe conversion of `f32` audio into the interleaved byte layout of a device.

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

/// Encodes left/right frames for a two-channel device, padding unused bytes with silence.
/// Returns the number of complete frames written; never allocates or locks.
pub fn write_stereo_frames(
    format: SampleFormat,
    stereo: &[[f32; 2]],
    destination: &mut [u8],
) -> usize {
    let sample_bytes = format.bytes_per_sample();
    let frame_bytes = sample_bytes * 2;
    let mut frames = 0;
    for (samples, frame) in stereo.iter().zip(destination.chunks_exact_mut(frame_bytes)) {
        for (&sample, slot) in samples.iter().zip(frame.chunks_exact_mut(sample_bytes)) {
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

/// Writes `mono` into `destination` as interleaved frames, repeating the sample on every channel.
///
/// Returns the number of frames written. Bytes of `destination` beyond the written frames are
/// zeroed (silence in every supported format). Never allocates and never panics.
pub fn write_mono_as_frames(
    format: SampleFormat,
    channels: usize,
    mono: &[f32],
    destination: &mut [u8],
) -> usize {
    let sample_bytes = format.bytes_per_sample();
    let frame_bytes = bytes_per_frame(format, channels);
    if frame_bytes == 0 {
        destination.fill(0);
        return 0;
    }

    let mut frames = 0;
    let mut frame_slots = destination.chunks_exact_mut(frame_bytes);
    for (&sample, frame) in mono.iter().zip(&mut frame_slots) {
        let encoded = encode_sample(format, sample);
        for channel_slot in frame.chunks_exact_mut(sample_bytes) {
            channel_slot.copy_from_slice(&encoded[..sample_bytes]);
        }
        frames += 1;
    }
    for frame in frame_slots {
        frame.fill(0);
    }
    let written_bytes = frames * frame_bytes;
    if let Some(tail) = destination.get_mut(written_bytes..) {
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
        let frames = write_stereo_frames(
            SampleFormat::Pcm24Packed,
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
    fn mono_is_duplicated_on_both_channels_in_pcm16() {
        let mut bytes = [0xAAu8; 8];
        let frames = write_mono_as_frames(SampleFormat::Pcm16, 2, &[1.0, -1.0], &mut bytes);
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
        write_mono_as_frames(SampleFormat::Pcm24Packed, 2, &[1.0], &mut bytes);
        // 8_388_607 = 0x7FFFFF little endian.
        assert_eq!(bytes, [0xFF, 0xFF, 0x7F, 0xFF, 0xFF, 0x7F]);

        let mut negative = [0u8; 3];
        write_mono_as_frames(SampleFormat::Pcm24Packed, 1, &[-1.0], &mut negative);
        // -8_388_607 = 0xFF800001 as i32, low three bytes 0x800001.
        assert_eq!(negative, [0x01, 0x00, 0x80]);
    }

    #[test]
    fn float_output_is_clamped() {
        let mut bytes = [0u8; 8];
        write_mono_as_frames(SampleFormat::Float32, 1, &[3.0, f32::NAN], &mut bytes);
        assert_eq!(&bytes[..4], &1.0f32.to_le_bytes());
        assert_eq!(&bytes[4..], &0.0f32.to_le_bytes());
    }

    #[test]
    fn missing_input_is_padded_with_silence() {
        let mut bytes = [0xFFu8; 12];
        let frames = write_mono_as_frames(SampleFormat::Pcm16, 2, &[1.0], &mut bytes);
        assert_eq!(frames, 1);
        assert!(bytes[4..].iter().all(|byte| *byte == 0));
    }

    #[test]
    fn extra_input_is_ignored() {
        let mut bytes = [0u8; 4];
        let frames = write_mono_as_frames(SampleFormat::Pcm16, 2, &[0.5, 0.5, 0.5], &mut bytes);
        assert_eq!(frames, 1);
    }

    #[test]
    fn zero_channels_writes_silence() {
        let mut bytes = [0xFFu8; 4];
        assert_eq!(
            write_mono_as_frames(SampleFormat::Pcm16, 0, &[1.0], &mut bytes),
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

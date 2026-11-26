//! Stream formats: the engine's internal format, the device formats it asks for, and the
//! `WAVEFORMATEXTENSIBLE` structures describing them.

use windows::Win32::Media::Audio::{WAVEFORMATEX, WAVEFORMATEXTENSIBLE, WAVEFORMATEXTENSIBLE_0};
use windows::core::GUID;

use crate::status::SampleFormat;

/// Sample rate of the whole engine, in hertz.
pub const ENGINE_SAMPLE_RATE: u32 = 48_000;

pub const WAVE_FORMAT_PCM_TAG: u16 = 1;
pub const WAVE_FORMAT_IEEE_FLOAT_TAG: u16 = 3;
pub const WAVE_FORMAT_EXTENSIBLE_TAG: u16 = 0xFFFE;
/// `cbSize` of a WAVEFORMATEXTENSIBLE: its size minus the WAVEFORMATEX header.
pub const EXTENSIBLE_EXTRA_BYTES: u16 = 22;
const BITS_PER_BYTE: u16 = 8;

pub const SUBTYPE_PCM: GUID = GUID::from_u128(0x00000001_0000_0010_8000_00aa00389b71);
pub const SUBTYPE_IEEE_FLOAT: GUID = GUID::from_u128(0x00000003_0000_0010_8000_00aa00389b71);

const SPEAKER_FRONT_LEFT: u32 = 0x1;
const SPEAKER_FRONT_RIGHT: u32 = 0x2;
const SPEAKER_FRONT_CENTER: u32 = 0x4;

/// 100-nanosecond units per second, the unit of WASAPI durations.
const HNS_PER_SECOND: u64 = 10_000_000;

/// Exclusive-mode sample formats tried for the cable, in order of preference.
///
/// Measured on `CABLE Input`: 24-bit packed and 16-bit PCM are accepted; 32-bit float and
/// 24-in-32 are rejected.
pub const EXCLUSIVE_CANDIDATES: [SampleFormat; 2] =
    [SampleFormat::Pcm24Packed, SampleFormat::Pcm16];

/// Whether a sample layout is IEEE float or integer PCM.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SampleKind {
    Float,
    Pcm,
    /// Compressed or unknown format, carrying the WAVEFORMATEX tag.
    Other(u16),
}

/// Plain description of a device mix format.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MixFormat {
    pub sample_rate: u32,
    pub channels: u16,
    pub bits_per_sample: u16,
    pub kind: SampleKind,
    pub channel_mask: u32,
}

impl MixFormat {
    pub fn is_f32(&self) -> bool {
        self.kind == SampleKind::Float && self.bits_per_sample == 32
    }
}

/// Speaker mask used when the device does not report one.
pub fn default_channel_mask(channels: u16) -> u32 {
    match channels {
        1 => SPEAKER_FRONT_CENTER,
        2 => SPEAKER_FRONT_LEFT | SPEAKER_FRONT_RIGHT,
        _ => 0,
    }
}

/// The 32-bit float stream opened in shared mode, derived from the device mix format.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SharedStreamPlan {
    pub sample_rate: u32,
    pub channels: u16,
    pub channel_mask: u32,
    /// True when Windows must convert between this format and the device mix format.
    pub needs_conversion: bool,
}

/// Plans an f32 shared stream at the engine rate that keeps the device channel count.
pub fn plan_shared_stream(mix: &MixFormat) -> SharedStreamPlan {
    let channel_mask = if mix.channel_mask == 0 {
        default_channel_mask(mix.channels)
    } else {
        mix.channel_mask
    };
    SharedStreamPlan {
        sample_rate: ENGINE_SAMPLE_RATE,
        channels: mix.channels,
        channel_mask,
        needs_conversion: !mix.is_f32() || mix.sample_rate != ENGINE_SAMPLE_RATE,
    }
}

fn extensible(
    sample_rate: u32,
    channels: u16,
    channel_mask: u32,
    container_bits: u16,
    valid_bits: u16,
    sub_format: GUID,
) -> WAVEFORMATEXTENSIBLE {
    let bytes_per_frame = channels * (container_bits / BITS_PER_BYTE);
    WAVEFORMATEXTENSIBLE {
        Format: WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_EXTENSIBLE_TAG,
            nChannels: channels,
            nSamplesPerSec: sample_rate,
            nAvgBytesPerSec: sample_rate * u32::from(bytes_per_frame),
            nBlockAlign: bytes_per_frame,
            wBitsPerSample: container_bits,
            cbSize: EXTENSIBLE_EXTRA_BYTES,
        },
        Samples: WAVEFORMATEXTENSIBLE_0 {
            wValidBitsPerSample: valid_bits,
        },
        dwChannelMask: channel_mask,
        SubFormat: sub_format,
    }
}

/// The f32 format of a shared stream.
pub fn shared_waveformat(plan: &SharedStreamPlan) -> WAVEFORMATEXTENSIBLE {
    extensible(
        plan.sample_rate,
        plan.channels,
        plan.channel_mask,
        32,
        32,
        SUBTYPE_IEEE_FLOAT,
    )
}

/// The format offered to `IsFormatSupported` and `Initialize` for an exclusive stream.
pub fn exclusive_waveformat(
    format: SampleFormat,
    sample_rate: u32,
    channels: u16,
) -> WAVEFORMATEXTENSIBLE {
    let (container_bits, valid_bits, sub_format) = match format {
        SampleFormat::Float32 => (32, 32, SUBTYPE_IEEE_FLOAT),
        SampleFormat::Pcm24Packed => (24, 24, SUBTYPE_PCM),
        SampleFormat::Pcm16 => (16, 16, SUBTYPE_PCM),
    };
    extensible(
        sample_rate,
        channels,
        default_channel_mask(channels),
        container_bits,
        valid_bits,
        sub_format,
    )
}

/// Frames to 100-ns units, rounded to nearest.
pub fn frames_to_hns(frames: u64, sample_rate: u32) -> i64 {
    let rate = u64::from(sample_rate).max(1);
    i64::try_from((frames * HNS_PER_SECOND + rate / 2) / rate).unwrap_or(i64::MAX)
}

/// 100-ns units to frames, rounded to nearest.
/// Converts a frame count at `from_rate` into frames at `to_rate`, rounded to nearest.
pub fn convert_frames(frames: u32, from_rate: u32, to_rate: u32) -> u32 {
    if from_rate == 0 || from_rate == to_rate {
        return frames;
    }
    let from = u64::from(from_rate);
    let converted = (u64::from(frames) * u64::from(to_rate) + from / 2) / from;
    u32::try_from(converted).unwrap_or(u32::MAX)
}

pub fn hns_to_frames(hns: i64, sample_rate: u32) -> u32 {
    let hns = u64::try_from(hns).unwrap_or(0);
    let frames = (hns * u64::from(sample_rate) + HNS_PER_SECOND / 2) / HNS_PER_SECOND;
    u32::try_from(frames).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    #[test]
    fn engine_period_frames_are_converted_to_the_engine_rate() {
        // A 44.1 kHz device engine with a 441-frame (10 ms) period is 480 frames at 48 kHz.
        assert_eq!(convert_frames(441, 44_100, 48_000), 480);
        assert_eq!(convert_frames(480, 48_000, 48_000), 480);
        assert_eq!(convert_frames(960, 96_000, 48_000), 480);
        assert_eq!(convert_frames(480, 0, 48_000), 480);
    }

    use super::*;

    fn mix(rate: u32, channels: u16, bits: u16, kind: SampleKind) -> MixFormat {
        MixFormat {
            sample_rate: rate,
            channels,
            bits_per_sample: bits,
            kind,
            channel_mask: 0,
        }
    }

    #[test]
    fn matching_float_mix_needs_no_conversion() {
        let plan = plan_shared_stream(&mix(48_000, 2, 32, SampleKind::Float));
        assert!(!plan.needs_conversion);
        assert_eq!(plan.channels, 2);
        assert_eq!(plan.channel_mask, 0x3);
    }

    #[test]
    fn other_rates_and_integer_mixes_need_conversion() {
        assert!(plan_shared_stream(&mix(44_100, 2, 32, SampleKind::Float)).needs_conversion);
        assert!(plan_shared_stream(&mix(48_000, 2, 16, SampleKind::Pcm)).needs_conversion);
    }

    #[test]
    fn plan_keeps_the_device_channel_count_and_engine_rate() {
        let plan = plan_shared_stream(&mix(44_100, 1, 24, SampleKind::Pcm));
        assert_eq!(plan.sample_rate, ENGINE_SAMPLE_RATE);
        assert_eq!(plan.channels, 1);
        assert_eq!(plan.channel_mask, default_channel_mask(1));
    }

    #[test]
    fn exclusive_pcm24_layout() {
        let wave = exclusive_waveformat(SampleFormat::Pcm24Packed, 48_000, 2);
        let (tag, channels, rate, align, bytes_per_second, bits, valid, mask, sub) = (
            wave.Format.wFormatTag,
            wave.Format.nChannels,
            wave.Format.nSamplesPerSec,
            wave.Format.nBlockAlign,
            wave.Format.nAvgBytesPerSec,
            wave.Format.wBitsPerSample,
            // SAFETY: `Samples` was initialised through its `wValidBitsPerSample` member.
            unsafe { wave.Samples.wValidBitsPerSample },
            wave.dwChannelMask,
            wave.SubFormat,
        );
        assert_eq!(tag, WAVE_FORMAT_EXTENSIBLE_TAG);
        assert_eq!(channels, 2);
        assert_eq!(rate, 48_000);
        assert_eq!(align, 6);
        assert_eq!(bytes_per_second, 288_000);
        assert_eq!(bits, 24);
        assert_eq!(valid, 24);
        assert_eq!(mask, 0x3);
        assert_eq!(sub, SUBTYPE_PCM);
    }

    #[test]
    fn exclusive_pcm16_layout() {
        let wave = exclusive_waveformat(SampleFormat::Pcm16, 48_000, 2);
        let (align, bits) = (wave.Format.nBlockAlign, wave.Format.wBitsPerSample);
        assert_eq!(align, 4);
        assert_eq!(bits, 16);
    }

    #[test]
    fn shared_format_is_float32() {
        let plan = plan_shared_stream(&mix(48_000, 2, 32, SampleKind::Float));
        let wave = shared_waveformat(&plan);
        let (align, sub) = (wave.Format.nBlockAlign, wave.SubFormat);
        assert_eq!(align, 8);
        assert_eq!(sub, SUBTYPE_IEEE_FLOAT);
    }

    #[test]
    fn candidates_prefer_24_bit_packed() {
        assert_eq!(EXCLUSIVE_CANDIDATES[0], SampleFormat::Pcm24Packed);
        assert_eq!(EXCLUSIVE_CANDIDATES[1], SampleFormat::Pcm16);
    }

    #[test]
    fn duration_conversions_round_trip() {
        // 96 frames at 48 kHz is exactly 2 ms.
        assert_eq!(frames_to_hns(96, 48_000), 20_000);
        assert_eq!(hns_to_frames(20_000, 48_000), 96);
        assert_eq!(hns_to_frames(100_000, 48_000), 480);
        assert_eq!(hns_to_frames(-5, 48_000), 0);
    }
}

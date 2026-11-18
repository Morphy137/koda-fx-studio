//! Pure description of audio stream formats and their WAVEFORMATEX representation.

use windows::Win32::Media::Audio::{WAVEFORMATEX, WAVEFORMATEXTENSIBLE, WAVEFORMATEXTENSIBLE_0};
use windows::core::GUID;

const WAVE_FORMAT_PCM_TAG: u16 = 1;
const WAVE_FORMAT_IEEE_FLOAT_TAG: u16 = 3;
const WAVE_FORMAT_EXTENSIBLE_TAG: u16 = 0xFFFE;
/// `cbSize` of a WAVEFORMATEXTENSIBLE: its size minus the WAVEFORMATEX header.
const EXTENSIBLE_EXTRA_BYTES: u16 = 22;
const BITS_PER_BYTE: u16 = 8;
pub const F32_BITS_PER_SAMPLE: u16 = 32;

const SUBTYPE_PCM: GUID = GUID::from_u128(0x00000001_0000_0010_8000_00aa00389b71);
const SUBTYPE_IEEE_FLOAT: GUID = GUID::from_u128(0x00000003_0000_0010_8000_00aa00389b71);

const SPEAKER_FRONT_LEFT: u32 = 0x1;
const SPEAKER_FRONT_RIGHT: u32 = 0x2;
const SPEAKER_FRONT_CENTER: u32 = 0x4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SampleKind {
    Float,
    Pcm,
    /// Compressed or unknown format, carrying the WAVEFORMATEX tag.
    Other(u16),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StreamFormat {
    pub sample_rate: u32,
    pub channels: u16,
    pub bits_per_sample: u16,
    pub kind: SampleKind,
    pub channel_mask: u32,
}

impl StreamFormat {
    /// 32-bit float interleaved format, the internal format of the probe.
    pub fn f32(sample_rate: u32, channels: u16, channel_mask: u32) -> Self {
        Self {
            sample_rate,
            channels,
            bits_per_sample: F32_BITS_PER_SAMPLE,
            kind: SampleKind::Float,
            channel_mask,
        }
    }

    pub fn is_f32(&self) -> bool {
        self.kind == SampleKind::Float && self.bits_per_sample == F32_BITS_PER_SAMPLE
    }

    pub fn describe(&self) -> String {
        let kind = match self.kind {
            SampleKind::Float => "float".to_owned(),
            SampleKind::Pcm => "PCM".to_owned(),
            SampleKind::Other(tag) => format!("format tag 0x{tag:04X}"),
        };
        format!(
            "{} Hz, {} ch, {}-bit {kind}",
            self.sample_rate, self.channels, self.bits_per_sample
        )
    }

    /// Builds the WAVEFORMATEXTENSIBLE passed to WASAPI for this format.
    pub fn to_waveformat_extensible(self) -> WAVEFORMATEXTENSIBLE {
        extensible_waveformat(&ExtensibleLayout {
            sample_rate: self.sample_rate,
            channels: self.channels,
            channel_mask: self.channel_mask,
            container_bits: self.bits_per_sample,
            valid_bits: self.bits_per_sample,
            kind: self.kind,
        })
    }
}

/// Everything a WAVEFORMATEXTENSIBLE describes; `valid_bits` may be smaller than the container
/// (for example 24 valid bits in a 32-bit container).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExtensibleLayout {
    pub sample_rate: u32,
    pub channels: u16,
    pub channel_mask: u32,
    pub container_bits: u16,
    pub valid_bits: u16,
    pub kind: SampleKind,
}

pub fn extensible_waveformat(layout: &ExtensibleLayout) -> WAVEFORMATEXTENSIBLE {
    let bytes_per_frame = layout.channels * (layout.container_bits / BITS_PER_BYTE);
    let sub_format = match layout.kind {
        SampleKind::Float => SUBTYPE_IEEE_FLOAT,
        SampleKind::Pcm | SampleKind::Other(_) => SUBTYPE_PCM,
    };
    WAVEFORMATEXTENSIBLE {
        Format: WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_EXTENSIBLE_TAG,
            nChannels: layout.channels,
            nSamplesPerSec: layout.sample_rate,
            nAvgBytesPerSec: layout.sample_rate * u32::from(bytes_per_frame),
            nBlockAlign: bytes_per_frame,
            wBitsPerSample: layout.container_bits,
            cbSize: EXTENSIBLE_EXTRA_BYTES,
        },
        Samples: WAVEFORMATEXTENSIBLE_0 {
            wValidBitsPerSample: layout.valid_bits,
        },
        dwChannelMask: layout.channel_mask,
        SubFormat: sub_format,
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

/// Format a stream is opened with, derived from the device mix format.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StreamFormatPlan {
    pub format: StreamFormat,
    /// True when the engine must convert between this format and the device mix format.
    pub needs_conversion: bool,
}

/// Plans an f32 stream at `internal_rate` that keeps the device channel count.
///
/// Conversion (`AUTOCONVERTPCM`) is requested only when the mix format is not already f32
/// or its sample rate differs from `internal_rate`.
pub fn plan_stream_format(mix: &StreamFormat, internal_rate: u32) -> StreamFormatPlan {
    let channel_mask = if mix.channel_mask == 0 {
        default_channel_mask(mix.channels)
    } else {
        mix.channel_mask
    };
    StreamFormatPlan {
        format: StreamFormat::f32(internal_rate, mix.channels, channel_mask),
        needs_conversion: !mix.is_f32() || mix.sample_rate != internal_rate,
    }
}

fn sample_kind(tag: u16, sub_format: Option<GUID>) -> SampleKind {
    match (tag, sub_format) {
        (WAVE_FORMAT_PCM_TAG, _) => SampleKind::Pcm,
        (WAVE_FORMAT_IEEE_FLOAT_TAG, _) => SampleKind::Float,
        (WAVE_FORMAT_EXTENSIBLE_TAG, Some(sub)) if sub == SUBTYPE_PCM => SampleKind::Pcm,
        (WAVE_FORMAT_EXTENSIBLE_TAG, Some(sub)) if sub == SUBTYPE_IEEE_FLOAT => SampleKind::Float,
        (other, _) => SampleKind::Other(other),
    }
}

/// Reads a WAVEFORMATEX (possibly extensible) into a plain description.
///
/// # Safety
/// `format` must point to a valid WAVEFORMATEX; when its `cbSize` is at least
/// [`EXTENSIBLE_EXTRA_BYTES`] the memory must hold a complete WAVEFORMATEXTENSIBLE.
pub unsafe fn read_waveformat(format: *const WAVEFORMATEX) -> StreamFormat {
    // SAFETY: the caller guarantees `format` points to a valid WAVEFORMATEX header.
    let header = unsafe { format.read_unaligned() };
    let tag = header.wFormatTag;
    let is_extensible =
        tag == WAVE_FORMAT_EXTENSIBLE_TAG && header.cbSize >= EXTENSIBLE_EXTRA_BYTES;

    let (sub_format, channel_mask) = if is_extensible {
        // SAFETY: cbSize says the allocation holds the full extensible structure.
        let extensible = unsafe { format.cast::<WAVEFORMATEXTENSIBLE>().read_unaligned() };
        (Some(extensible.SubFormat), extensible.dwChannelMask)
    } else {
        (None, 0)
    };

    StreamFormat {
        sample_rate: header.nSamplesPerSec,
        channels: header.nChannels,
        bits_per_sample: header.wBitsPerSample,
        kind: sample_kind(tag, sub_format),
        channel_mask,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_RATE: u32 = 48_000;

    fn pcm_mix(sample_rate: u32, channels: u16) -> StreamFormat {
        StreamFormat {
            sample_rate,
            channels,
            bits_per_sample: 24,
            kind: SampleKind::Pcm,
            channel_mask: 0,
        }
    }

    #[test]
    fn builds_f32_extensible_format() {
        let format = StreamFormat::f32(SAMPLE_RATE, 2, default_channel_mask(2));
        let wave = format.to_waveformat_extensible();
        let (tag, channels, rate, align, bytes_per_second, size) = (
            wave.Format.wFormatTag,
            wave.Format.nChannels,
            wave.Format.nSamplesPerSec,
            wave.Format.nBlockAlign,
            wave.Format.nAvgBytesPerSec,
            wave.Format.cbSize,
        );
        let (mask, sub_format) = (wave.dwChannelMask, wave.SubFormat);
        assert_eq!(tag, WAVE_FORMAT_EXTENSIBLE_TAG);
        assert_eq!(channels, 2);
        assert_eq!(rate, SAMPLE_RATE);
        assert_eq!(align, 8);
        assert_eq!(bytes_per_second, SAMPLE_RATE * 8);
        assert_eq!(size, EXTENSIBLE_EXTRA_BYTES);
        assert_eq!(mask, 0x3);
        assert_eq!(sub_format, SUBTYPE_IEEE_FLOAT);
    }

    #[test]
    fn extensible_format_round_trips_through_reader() {
        let format = StreamFormat::f32(44_100, 1, default_channel_mask(1));
        let wave = format.to_waveformat_extensible();
        let pointer = (&wave as *const WAVEFORMATEXTENSIBLE).cast::<WAVEFORMATEX>();
        // SAFETY: `pointer` refers to a fully initialised WAVEFORMATEXTENSIBLE living on the stack.
        let read_back = unsafe { read_waveformat(pointer) };
        assert_eq!(read_back, format);
    }

    #[test]
    fn plain_pcm_header_is_read_without_extension() {
        let header = WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_PCM_TAG,
            nChannels: 2,
            nSamplesPerSec: SAMPLE_RATE,
            nAvgBytesPerSec: SAMPLE_RATE * 4,
            nBlockAlign: 4,
            wBitsPerSample: 16,
            cbSize: 0,
        };
        // SAFETY: `header` is a valid, fully initialised WAVEFORMATEX.
        let format = unsafe { read_waveformat(&header) };
        assert_eq!(format.kind, SampleKind::Pcm);
        assert_eq!(format.bits_per_sample, 16);
        assert_eq!(format.channel_mask, 0);
    }

    #[test]
    fn matching_float_mix_needs_no_conversion() {
        let mix = StreamFormat::f32(SAMPLE_RATE, 1, 0);
        let plan = plan_stream_format(&mix, SAMPLE_RATE);
        assert!(!plan.needs_conversion);
        assert_eq!(plan.format.channel_mask, default_channel_mask(1));
        assert!(plan.format.is_f32());
    }

    #[test]
    fn different_sample_rate_needs_conversion() {
        let mix = StreamFormat::f32(44_100, 2, 0x3);
        let plan = plan_stream_format(&mix, SAMPLE_RATE);
        assert!(plan.needs_conversion);
        assert_eq!(plan.format.sample_rate, SAMPLE_RATE);
        assert_eq!(plan.format.channels, 2);
    }

    #[test]
    fn integer_mix_needs_conversion_even_at_same_rate() {
        let plan = plan_stream_format(&pcm_mix(SAMPLE_RATE, 1), SAMPLE_RATE);
        assert!(plan.needs_conversion);
        assert!(plan.format.is_f32());
    }

    #[test]
    fn describes_formats_for_humans() {
        assert_eq!(
            StreamFormat::f32(SAMPLE_RATE, 2, 3).describe(),
            "48000 Hz, 2 ch, 32-bit float"
        );
        assert_eq!(
            pcm_mix(SAMPLE_RATE, 1).describe(),
            "48000 Hz, 1 ch, 24-bit PCM"
        );
    }

    #[test]
    fn unknown_tags_are_preserved() {
        assert_eq!(sample_kind(0x0055, None), SampleKind::Other(0x0055));
    }
}

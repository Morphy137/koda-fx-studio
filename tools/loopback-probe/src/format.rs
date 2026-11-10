//! Capture format chosen by the probe (process loopback has no usable mix format).

use windows::Win32::Media::Audio::WAVEFORMATEX;

pub const DEFAULT_SAMPLE_RATE: u32 = 48_000;
pub const MIN_SAMPLE_RATE: u32 = 8_000;
pub const MAX_SAMPLE_RATE: u32 = 192_000;
/// Process loopback is always requested as stereo.
pub const CAPTURE_CHANNELS: u16 = 2;
const BITS_PER_BYTE: u16 = 8;
/// `WAVE_FORMAT_PCM` from mmreg.h (also the WAV `fmt ` chunk tag).
pub const FORMAT_TAG_PCM: u16 = 1;
/// `WAVE_FORMAT_IEEE_FLOAT` from mmreg.h (also the WAV `fmt ` chunk tag).
pub const FORMAT_TAG_IEEE_FLOAT: u16 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SampleFormat {
    Float32,
    Pcm16,
}

impl SampleFormat {
    pub fn bits_per_sample(self) -> u16 {
        match self {
            Self::Float32 => 32,
            Self::Pcm16 => 16,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Float32 => "32-bit float",
            Self::Pcm16 => "16-bit PCM",
        }
    }

    fn format_tag(self) -> u16 {
        match self {
            Self::Float32 => FORMAT_TAG_IEEE_FLOAT,
            Self::Pcm16 => FORMAT_TAG_PCM,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CaptureFormat {
    pub sample_format: SampleFormat,
    pub sample_rate: u32,
    pub channels: u16,
}

impl CaptureFormat {
    pub fn stereo(sample_format: SampleFormat, sample_rate: u32) -> Self {
        Self {
            sample_format,
            sample_rate,
            channels: CAPTURE_CHANNELS,
        }
    }

    pub fn block_align(self) -> u16 {
        self.channels * (self.sample_format.bits_per_sample() / BITS_PER_BYTE)
    }

    /// Plain `WAVEFORMATEX` (no extensible part), as in Microsoft's ApplicationLoopback sample.
    pub fn to_waveformatex(self) -> WAVEFORMATEX {
        let block_align = self.block_align();
        WAVEFORMATEX {
            wFormatTag: self.sample_format.format_tag(),
            nChannels: self.channels,
            nSamplesPerSec: self.sample_rate,
            nAvgBytesPerSec: self.sample_rate * u32::from(block_align),
            nBlockAlign: block_align,
            wBitsPerSample: self.sample_format.bits_per_sample(),
            cbSize: 0,
        }
    }

    pub fn describe(self) -> String {
        format!(
            "{} Hz, {} ch, {}",
            self.sample_rate,
            self.channels,
            self.sample_format.label()
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn float_stereo_waveformat_is_consistent() {
        let format = CaptureFormat::stereo(SampleFormat::Float32, 48_000).to_waveformatex();
        assert_eq!({ format.wFormatTag }, 3);
        assert_eq!({ format.nChannels }, 2);
        assert_eq!({ format.nBlockAlign }, 8);
        assert_eq!({ format.wBitsPerSample }, 32);
        assert_eq!({ format.nAvgBytesPerSec }, 384_000);
        assert_eq!({ format.cbSize }, 0);
    }

    #[test]
    fn pcm16_stereo_waveformat_is_consistent() {
        let format = CaptureFormat::stereo(SampleFormat::Pcm16, 44_100).to_waveformatex();
        assert_eq!({ format.wFormatTag }, 1);
        assert_eq!({ format.nBlockAlign }, 4);
        assert_eq!({ format.wBitsPerSample }, 16);
        assert_eq!({ format.nAvgBytesPerSec }, 176_400);
    }
}

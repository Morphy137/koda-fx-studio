//! Minimal 32-bit float WAV writer (written after the capture ends, never from the audio thread).

use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;

use crate::error::{Context, ProbeError, Result};
use crate::format::FORMAT_TAG_IEEE_FLOAT;

const FLOAT_BITS_PER_SAMPLE: u16 = 32;
const FLOAT_BYTES_PER_SAMPLE: u16 = FLOAT_BITS_PER_SAMPLE / 8;
/// `fmt ` chunk body for a non-PCM format: WAVEFORMATEX including `cbSize`.
const FMT_CHUNK_SIZE: u32 = 18;
/// `fact` chunk body: the frame count (required for non-PCM formats).
const FACT_CHUNK_SIZE: u32 = 4;
const CHUNK_HEADER_SIZE: u32 = 8;
const RIFF_FORM_TYPE_SIZE: u32 = 4;
pub const HEADER_SIZE: usize = (RIFF_FORM_TYPE_SIZE
    + CHUNK_HEADER_SIZE
    + FMT_CHUNK_SIZE
    + CHUNK_HEADER_SIZE
    + FACT_CHUNK_SIZE
    + CHUNK_HEADER_SIZE
    + CHUNK_HEADER_SIZE) as usize;

/// Encodes the header of a 32-bit float WAV holding `frame_count` interleaved frames.
pub fn encode_float_header(
    sample_rate: u32,
    channels: u16,
    frame_count: u32,
) -> Result<[u8; HEADER_SIZE]> {
    let block_align = channels * FLOAT_BYTES_PER_SAMPLE;
    let data_size = frame_count
        .checked_mul(u32::from(block_align))
        .ok_or_else(|| ProbeError::new("capture too large for a WAV file"))?;
    let riff_size = (HEADER_SIZE as u32 - CHUNK_HEADER_SIZE)
        .checked_add(data_size)
        .ok_or_else(|| ProbeError::new("capture too large for a WAV file"))?;

    let mut header = [0u8; HEADER_SIZE];
    let mut cursor = HeaderCursor::new(&mut header);
    cursor.bytes(b"RIFF");
    cursor.u32(riff_size);
    cursor.bytes(b"WAVE");
    cursor.bytes(b"fmt ");
    cursor.u32(FMT_CHUNK_SIZE);
    cursor.u16(FORMAT_TAG_IEEE_FLOAT);
    cursor.u16(channels);
    cursor.u32(sample_rate);
    cursor.u32(sample_rate * u32::from(block_align));
    cursor.u16(block_align);
    cursor.u16(FLOAT_BITS_PER_SAMPLE);
    cursor.u16(0); // cbSize
    cursor.bytes(b"fact");
    cursor.u32(FACT_CHUNK_SIZE);
    cursor.u32(frame_count);
    cursor.bytes(b"data");
    cursor.u32(data_size);
    Ok(header)
}

struct HeaderCursor<'a> {
    buffer: &'a mut [u8],
    position: usize,
}

impl<'a> HeaderCursor<'a> {
    fn new(buffer: &'a mut [u8]) -> Self {
        Self {
            buffer,
            position: 0,
        }
    }

    fn bytes(&mut self, bytes: &[u8]) {
        self.buffer[self.position..self.position + bytes.len()].copy_from_slice(bytes);
        self.position += bytes.len();
    }

    fn u16(&mut self, value: u16) {
        self.bytes(&value.to_le_bytes());
    }

    fn u32(&mut self, value: u32) {
        self.bytes(&value.to_le_bytes());
    }
}

/// Writes interleaved float samples to `path` (overwriting it).
pub fn write_float_wav(
    path: &Path,
    sample_rate: u32,
    channels: u16,
    samples: &[f32],
) -> Result<()> {
    let frame_count = u32::try_from(samples.len() / usize::from(channels))
        .map_err(|_| ProbeError::new("capture too large for a WAV file"))?;
    let header = encode_float_header(sample_rate, channels, frame_count)?;
    let file = File::create(path).context(&format!("create {}", path.display()))?;
    let mut writer = BufWriter::new(file);
    writer.write_all(&header).context("write WAV header")?;
    for sample in samples {
        writer
            .write_all(&sample.to_le_bytes())
            .context("write WAV samples")?;
    }
    writer.flush().context("flush WAV file")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read_u32(bytes: &[u8], offset: usize) -> u32 {
        u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
    }

    fn read_u16(bytes: &[u8], offset: usize) -> u16 {
        u16::from_le_bytes(bytes[offset..offset + 2].try_into().unwrap())
    }

    #[test]
    fn header_layout_matches_the_wav_specification() {
        let header = encode_float_header(48_000, 2, 1_000).unwrap();
        assert_eq!(HEADER_SIZE, 58);
        assert_eq!(&header[0..4], b"RIFF");
        assert_eq!(read_u32(&header, 4), 50 + 8_000);
        assert_eq!(&header[8..12], b"WAVE");
        assert_eq!(&header[12..16], b"fmt ");
        assert_eq!(read_u32(&header, 16), 18);
        assert_eq!(read_u16(&header, 20), 3);
        assert_eq!(read_u16(&header, 22), 2);
        assert_eq!(read_u32(&header, 24), 48_000);
        assert_eq!(read_u32(&header, 28), 384_000);
        assert_eq!(read_u16(&header, 32), 8);
        assert_eq!(read_u16(&header, 34), 32);
        assert_eq!(read_u16(&header, 36), 0);
        assert_eq!(&header[38..42], b"fact");
        assert_eq!(read_u32(&header, 42), 4);
        assert_eq!(read_u32(&header, 46), 1_000);
        assert_eq!(&header[50..54], b"data");
        assert_eq!(read_u32(&header, 54), 8_000);
    }

    #[test]
    fn oversized_capture_is_rejected() {
        assert!(encode_float_header(48_000, 2, u32::MAX).is_err());
    }

    #[test]
    fn empty_capture_produces_a_valid_header() {
        let header = encode_float_header(44_100, 2, 0).unwrap();
        assert_eq!(read_u32(&header, 4), 50);
        assert_eq!(read_u32(&header, 54), 0);
    }
}

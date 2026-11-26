//! Decoding of sound files into stereo `f32` frames at the engine rate.
//!
//! Everything here allocates and reads files: call it from a control or worker thread only.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{CODEC_TYPE_NULL, DecoderOptions};
use symphonia::core::errors::Error as MediaError;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

use crate::error::DecodeError;
use crate::resample::Resampler;
use crate::{BYTES_PER_FRAME, MAX_DECODED_BYTES, MAX_FILE_BYTES, MAX_SOUND_SECONDS};

type Frame = [f32; 2];

const RIFF_HEADER_BYTES: usize = 12;
const RIFF_SIZE_OFFSET: usize = 4;
/// Size field written by streaming encoders that do not know the final length.
const RIFF_UNKNOWN_SIZE: u32 = u32::MAX;
/// Bytes that precede the size-counted part of a RIFF file (tag and size field).
const RIFF_PREAMBLE_BYTES: u64 = 8;
const MIN_SOURCE_RATE: u32 = 8_000;
const MAX_SOURCE_RATE: u32 = 192_000;
/// Damaged packets in the middle of a stream that are skipped before the file is rejected.
const MAX_SKIPPED_PACKETS: u32 = 8;

/// A decoded sound: stereo frames at [`SAMPLE_RATE`].
#[derive(Debug, Clone, PartialEq)]
pub struct DecodedAudio {
    frames: Vec<Frame>,
}

impl DecodedAudio {
    pub fn frames(&self) -> &[Frame] {
        &self.frames
    }

    pub fn into_frames(self) -> Vec<Frame> {
        self.frames
    }

    pub fn len_frames(&self) -> usize {
        self.frames.len()
    }

    pub fn is_empty(&self) -> bool {
        self.frames.is_empty()
    }
}

/// Decodes a WAV, MP3, OGG/Vorbis or FLAC file into stereo frames at 48 kHz (mono is duplicated
/// on both channels).
pub fn decode_file(path: impl AsRef<Path>) -> Result<DecodedAudio, DecodeError> {
    let mut file = File::open(path).map_err(unreadable)?;
    let file_size = file.metadata().map_err(unreadable)?.len();
    if file_size > MAX_FILE_BYTES {
        return Err(DecodeError::TooLarge);
    }
    reject_truncated_wav(&mut file, file_size)?;

    let stream = MediaSourceStream::new(Box::new(file), Default::default());
    let mut format = symphonia::default::get_probe()
        .format(
            &Hint::new(),
            stream,
            &FormatOptions::default(),
            &MetadataOptions::default(),
        )
        .map_err(probe_error)?
        .format;
    let track = format
        .tracks()
        .iter()
        .find(|track| track.codec_params.codec != CODEC_TYPE_NULL)
        .ok_or(DecodeError::Unsupported)?;
    let track_id = track.id;
    let rate = track
        .codec_params
        .sample_rate
        .ok_or(DecodeError::Unsupported)?;
    if !(MIN_SOURCE_RATE..=MAX_SOURCE_RATE).contains(&rate) {
        return Err(DecodeError::Unsupported);
    }
    let max_source_frames = rate as usize * MAX_SOUND_SECONDS as usize;
    if track
        .codec_params
        .n_frames
        .is_some_and(|frames| frames > max_source_frames as u64)
    {
        return Err(DecodeError::TooLong);
    }
    let mut decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())
        .map_err(|error| match error {
            MediaError::Unsupported(_) => DecodeError::Unsupported,
            other => unreadable(other),
        })?;

    // Source frames are resampled as they arrive, so the only full-length buffer is the
    // result. The header's frame count, when present, sizes it once instead of letting it
    // double while it grows.
    let mut resampler = Resampler::new(rate);
    let mut frames: Vec<Frame> = Vec::new();
    if let Some(source_frames) = track.codec_params.n_frames {
        let expected = resampler.output_frames(source_frames);
        frames
            .try_reserve_exact(expected.min(max_decoded_frames() as u64) as usize)
            .map_err(unreadable)?;
    }
    let mut source_frames = 0_usize;
    let mut chunk: Vec<Frame> = Vec::new();
    let mut scratch: Option<SampleBuffer<f32>> = None;
    let mut skipped = 0u32;
    let mut last_decode_failed = false;
    loop {
        let packet = match format.next_packet() {
            Ok(packet) => packet,
            Err(MediaError::IoError(error))
                if error.kind() == std::io::ErrorKind::UnexpectedEof =>
            {
                break;
            }
            Err(MediaError::ResetRequired) => return Err(DecodeError::Unsupported),
            Err(error) => return Err(unreadable(error)),
        };
        if packet.track_id() != track_id {
            continue;
        }
        let decoded = match decoder.decode(&packet) {
            Ok(decoded) => decoded,
            Err(MediaError::DecodeError(_)) => {
                skipped += 1;
                last_decode_failed = true;
                if skipped > MAX_SKIPPED_PACKETS {
                    return Err(DecodeError::Unreadable("too many damaged packets".into()));
                }
                continue;
            }
            Err(error) => return Err(unreadable(error)),
        };
        last_decode_failed = false;
        let spec = *decoded.spec();
        let channels = spec.channels.count();
        if !(1..=2).contains(&channels) || spec.rate != rate {
            return Err(DecodeError::Unsupported);
        }
        source_frames = source_frames.saturating_add(decoded.frames());
        if source_frames > max_source_frames {
            return Err(DecodeError::TooLong);
        }
        let capacity = decoded.capacity() as u64;
        let buffer = match &mut scratch {
            Some(buffer) if buffer.capacity() >= decoded.capacity() * channels => buffer,
            slot => slot.insert(SampleBuffer::<f32>::new(capacity, spec)),
        };
        buffer.copy_interleaved_ref(decoded);
        chunk.clear();
        push_frames(&mut chunk, buffer.samples(), channels)?;
        resampler.push(&chunk, &mut frames);
        if frames.len() > max_decoded_frames() {
            return Err(DecodeError::TooLong);
        }
    }
    if last_decode_failed {
        return Err(DecodeError::Unreadable("truncated stream".into()));
    }
    resampler.finish(&mut frames);
    if frames.is_empty() {
        return Err(DecodeError::Empty);
    }
    Ok(DecodedAudio { frames })
}

/// Frames that fit the byte limit of one decoded sound.
const fn max_decoded_frames() -> usize {
    MAX_DECODED_BYTES / BYTES_PER_FRAME
}

fn push_frames(
    frames: &mut Vec<Frame>,
    interleaved: &[f32],
    channels: usize,
) -> Result<(), DecodeError> {
    if interleaved.iter().any(|sample| !sample.is_finite()) {
        return Err(DecodeError::Unreadable("non-finite sample".into()));
    }
    frames.extend(interleaved.chunks_exact(channels).map(|samples| {
        let left = samples[0];
        [left, samples.get(1).copied().unwrap_or(left)]
    }));
    Ok(())
}

/// A WAV whose header promises more data than the file holds was cut short.
fn reject_truncated_wav(file: &mut File, file_size: u64) -> Result<(), DecodeError> {
    let mut header = [0u8; RIFF_HEADER_BYTES];
    let read = file.read(&mut header).map_err(unreadable)?;
    file.seek(SeekFrom::Start(0)).map_err(unreadable)?;
    if read < RIFF_HEADER_BYTES || &header[..4] != b"RIFF" || &header[8..] != b"WAVE" {
        return Ok(());
    }
    let declared = u32::from_le_bytes([
        header[RIFF_SIZE_OFFSET],
        header[RIFF_SIZE_OFFSET + 1],
        header[RIFF_SIZE_OFFSET + 2],
        header[RIFF_SIZE_OFFSET + 3],
    ]);
    if declared != 0
        && declared != RIFF_UNKNOWN_SIZE
        && u64::from(declared) + RIFF_PREAMBLE_BYTES > file_size
    {
        return Err(DecodeError::Unreadable("truncated WAV file".into()));
    }
    Ok(())
}

fn probe_error(error: MediaError) -> DecodeError {
    match error {
        MediaError::Unsupported(_) => DecodeError::Unsupported,
        other => unreadable(other),
    }
}

fn unreadable(error: impl std::fmt::Display) -> DecodeError {
    DecodeError::Unreadable(error.to_string())
}

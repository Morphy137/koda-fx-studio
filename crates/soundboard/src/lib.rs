//! Offline decoding for soundboard assets. Never call from an audio callback.
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::Path,
};
use symphonia::core::{
    audio::SampleBuffer, codecs::DecoderOptions, formats::FormatOptions, io::MediaSourceStream,
    meta::MetadataOptions, probe::Hint,
};
#[derive(Debug)]
pub struct DecodedAudio {
    pub samples: Vec<f32>,
}
#[derive(Debug)]
pub enum DecodeError {
    Io(std::io::Error),
    Media(symphonia::core::errors::Error),
    UnsupportedFormat,
    DurationLimit,
    FileSizeLimit,
    Empty,
    InvalidSamples,
}
impl std::fmt::Display for DecodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for DecodeError {}
/// Maximum input file size, in bytes.
pub const MAX_FILE_BYTES: u64 = 64 * 1024 * 1024;
/// Maximum duration in seconds.
pub const MAX_DURATION_SECONDS: u32 = 60;
/// Output sample rate.
pub const SAMPLE_RATE: u32 = 48_000;
/// Decodes a file off the real-time audio thread.
pub fn decode_file(path: impl AsRef<Path>) -> Result<DecodedAudio, DecodeError> {
    let mut file = File::open(path).map_err(DecodeError::Io)?;
    let file_size = file.metadata().map_err(DecodeError::Io)?.len();
    if file_size > MAX_FILE_BYTES {
        return Err(DecodeError::FileSizeLimit);
    }
    let mut header = [0u8; 12];
    let n = file.read(&mut header).map_err(DecodeError::Io)?;
    if n == 12
        && &header[..4] == b"RIFF"
        && &header[8..] == b"WAVE"
        && u64::from(u32::from_le_bytes(header[4..8].try_into().unwrap())) + 8 > file_size
    {
        return Err(DecodeError::Io(std::io::Error::new(
            std::io::ErrorKind::UnexpectedEof,
            "truncated WAV",
        )));
    }
    file.seek(SeekFrom::Start(0)).map_err(DecodeError::Io)?;
    let stream = MediaSourceStream::new(Box::new(file), Default::default());
    let mut format = symphonia::default::get_probe()
        .format(
            &Hint::new(),
            stream,
            &FormatOptions::default(),
            &MetadataOptions::default(),
        )
        .map_err(|error| match error {
            symphonia::core::errors::Error::Unsupported(_) => DecodeError::UnsupportedFormat,
            other => DecodeError::Media(other),
        })?
        .format;
    let track = format.default_track().ok_or(DecodeError::Empty)?;
    let id = track.id;
    let mut decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())
        .map_err(DecodeError::Media)?;
    let mut samples = Vec::new();
    let mut spec = None;
    loop {
        let packet = match format.next_packet() {
            Ok(p) => p,
            Err(symphonia::core::errors::Error::IoError(e))
                if e.kind() == std::io::ErrorKind::UnexpectedEof =>
            {
                break;
            }
            Err(e) => return Err(DecodeError::Media(e)),
        };
        if packet.track_id() != id {
            continue;
        }
        let audio = decoder.decode(&packet).map_err(DecodeError::Media)?;
        if let Some(previous) = spec {
            if previous != *audio.spec() {
                return Err(DecodeError::UnsupportedFormat);
            }
        } else {
            spec = Some(*audio.spec());
        }
        let channels = audio.spec().channels.count();
        let rate = audio.spec().rate;
        if !(1..=2).contains(&channels) || !(8_000..=192_000).contains(&rate) {
            return Err(DecodeError::UnsupportedFormat);
        }
        if audio.capacity() > 192_000
            || samples
                .len()
                .saturating_add(audio.frames().saturating_mul(channels))
                > rate as usize * MAX_DURATION_SECONDS as usize * channels
        {
            return Err(DecodeError::DurationLimit);
        }
        let mut buf = SampleBuffer::<f32>::new(audio.capacity() as u64, *audio.spec());
        buf.copy_interleaved_ref(audio);
        if buf.samples().iter().any(|x| !x.is_finite()) {
            return Err(DecodeError::InvalidSamples);
        }
        samples.extend_from_slice(buf.samples());
    }
    let spec = spec.ok_or(DecodeError::Empty)?;
    let channels = spec.channels.count();
    if !(1..=2).contains(&channels) || spec.rate == 0 {
        return Err(DecodeError::UnsupportedFormat);
    }
    let frames = samples.len() / channels;
    let output_frames = (frames as u64 * 48_000 / u64::from(spec.rate)) as usize;
    if output_frames == 0 {
        return Err(DecodeError::Empty);
    }
    let mut output = Vec::with_capacity(output_frames * 2);
    for i in 0..output_frames {
        let position = i as u64 * u64::from(spec.rate);
        let index = (position / 48_000) as usize;
        let fraction = (position % 48_000) as f32 / 48_000.0;
        if spec.rate > SAMPLE_RATE {
            // Windowed-sinc low-pass, evaluated at the output position. The
            // Hann window bounds work and the normalized weights preserve DC.
            let center = position as f64 / f64::from(SAMPLE_RATE);
            let cutoff = 0.45 * f64::from(SAMPLE_RATE) / f64::from(spec.rate);
            let mut sum = [0.0f64; 2];
            let mut norm = 0.0;
            for tap in -31..=32 {
                let source = index as i64 + tap;
                let distance = center - source as f64;
                if distance.abs() >= 32.0 {
                    continue;
                }
                let x = 2.0 * cutoff * distance;
                let sinc = if x.abs() < 1e-12 {
                    1.0
                } else {
                    (std::f64::consts::PI * x).sin() / (std::f64::consts::PI * x)
                };
                let weight = 2.0
                    * cutoff
                    * sinc
                    * (0.5 + 0.5 * (std::f64::consts::PI * distance / 32.0).cos());
                let source = source.clamp(0, frames as i64 - 1) as usize;
                for channel in 0..2 {
                    sum[channel] +=
                        f64::from(samples[source * channels + channel.min(channels - 1)]) * weight;
                }
                norm += weight;
            }
            output.extend(sum.map(|sample| (sample / norm) as f32));
        } else {
            let next = (index + 1).min(frames - 1);
            for channel in 0..2 {
                let channel = channel.min(channels - 1);
                let a = samples[index * channels + channel];
                let b = samples[next * channels + channel];
                output.push(a + (b - a) * fraction);
            }
        }
    }
    Ok(DecodedAudio { samples: output })
}

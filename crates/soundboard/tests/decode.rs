use fs_soundboard::decode_file;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};
static NEXT: AtomicU64 = AtomicU64::new(0);
struct Fixture(PathBuf);
impl AsRef<Path> for Fixture {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn wav(rate: u32, channels: u16, samples: &[i16]) -> Fixture {
    let mut data = Vec::new();
    let size = (samples.len() * 2) as u32;
    data.extend(b"RIFF");
    data.extend((36 + size).to_le_bytes());
    data.extend(b"WAVEfmt ");
    data.extend(16u32.to_le_bytes());
    data.extend(1u16.to_le_bytes());
    data.extend(channels.to_le_bytes());
    data.extend(rate.to_le_bytes());
    data.extend((rate * channels as u32 * 2).to_le_bytes());
    data.extend((channels * 2).to_le_bytes());
    data.extend(16u16.to_le_bytes());
    data.extend(b"data");
    data.extend(size.to_le_bytes());
    for sample in samples {
        data.extend(sample.to_le_bytes());
    }
    let path = PathBuf::from(
        std::env::var_os("TMPDIR").expect("TMPDIR must be set to a scratch directory"),
    )
    .join(format!(
        "fs-soundboard-{}-{}.wav",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::write(&path, data).unwrap();
    Fixture(path)
}
#[test]
fn sub_output_frame_is_reported_as_empty() {
    assert!(matches!(
        decode_file(wav(192_000, 1, &[1])),
        Err(fs_soundboard::DecodeError::Empty)
    ));
}

#[test]
fn empty_wav_is_reported_as_empty() {
    assert!(matches!(
        decode_file(wav(48_000, 1, &[])),
        Err(fs_soundboard::DecodeError::Empty)
    ));
}

#[test]
fn downsampling_preserves_audible_tone() {
    let samples: Vec<i16> = (0..9600)
        .map(|i| (20_000.0 * (std::f64::consts::TAU * 1000.0 * i as f64 / 96_000.0).sin()) as i16)
        .collect();
    let audio = decode_file(wav(96_000, 1, &samples)).unwrap();
    let center = &audio.samples[200..audio.samples.len() - 200];
    let rms = (center.iter().map(|x| x * x).sum::<f32>() / center.len() as f32).sqrt();
    assert!((0.42..0.45).contains(&rms), "passband RMS {rms}");
}

#[test]
fn downsampling_rejects_above_nyquist_tone() {
    let samples: Vec<i16> = (0..9600)
        .map(|i| (20_000.0 * (std::f64::consts::TAU * 30_000.0 * i as f64 / 96_000.0).sin()) as i16)
        .collect();
    let audio = decode_file(wav(96_000, 1, &samples)).unwrap();
    let center = &audio.samples[200..audio.samples.len() - 200];
    let rms = (center.iter().map(|x| x * x).sum::<f32>() / center.len() as f32).sqrt();
    assert!(rms < 0.02, "aliased RMS {rms}");
}

#[test]
fn unknown_format_has_specific_error() {
    let path = wav(48_000, 1, &[1]);
    fs::write(&path, b"not a recognized audio file at all").unwrap();
    assert!(matches!(
        decode_file(&path),
        Err(fs_soundboard::DecodeError::UnsupportedFormat)
    ));
}

#[test]
fn rejects_wav_whose_data_chunk_extends_past_file_even_if_riff_size_is_small() {
    let path = wav(48_000, 1, &vec![1000; 10000]);
    let mut bytes = fs::read(&path).unwrap();
    bytes.truncate(bytes.len() - 100);
    let size = (bytes.len() - 8) as u32;
    bytes[4..8].copy_from_slice(&size.to_le_bytes());
    fs::write(&path, bytes).unwrap();
    assert!(decode_file(&path).is_err());
}

#[test]
fn rejects_truncated_wav_instead_of_accepting_partial_audio() {
    let path = wav(48_000, 1, &vec![1000; 10_000]);
    let mut bytes = fs::read(&path).unwrap();
    bytes.truncate(bytes.len() - 100);
    fs::write(&path, bytes).unwrap();
    assert!(decode_file(&path).is_err());
}

#[test]
fn decodes_stereo_wav_at_48khz_without_altering_channels() {
    let path = wav(48_000, 2, &[16384, -16384, 8192, -8192]);
    let result = decode_file(&path).unwrap();
    assert_eq!(result.samples, vec![0.5, -0.5, 0.25, -0.25]);
}
#[test]
fn mono_24khz_is_upsampled_and_duplicated_to_stereo() {
    let path = wav(24_000, 1, &[0, 16384, 0, -16384]);
    let result = decode_file(&path).unwrap();
    assert_eq!(
        result.samples,
        vec![
            0.0, 0.0, 0.25, 0.25, 0.5, 0.5, 0.25, 0.25, 0.0, 0.0, -0.25, -0.25, -0.5, -0.5, -0.5,
            -0.5
        ]
    );
}
#[test]
fn rejects_audio_over_sixty_seconds_with_specific_error() {
    let path = wav(8_000, 1, &vec![0; 8_000 * 61]);
    let error = decode_file(&path).unwrap_err();
    assert!(format!("{error:?}").contains("DurationLimit"));
}

#[test]
fn decodes_generated_mp3_ogg_and_flac_fixtures() {
    for name in ["tone.mp3", "tone.ogg", "tone.flac"] {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(name);
        let audio = decode_file(path).unwrap();
        assert!(
            (7_000..=14_000).contains(&audio.samples.len()),
            "{name}: {}",
            audio.samples.len()
        );
        assert!(audio.samples.iter().all(|x| x.is_finite()));
        assert!(audio.samples.iter().any(|x| x.abs() > 0.02));
        assert!(
            audio
                .samples
                .as_chunks::<2>()
                .0
                .iter()
                .all(|frame| frame[0] == frame[1])
        );
    }
}

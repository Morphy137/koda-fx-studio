use fs_soundboard::{
    DecodeError, MAX_FILE_BYTES, MAX_SOUND_FRAMES, MAX_SOUND_SECONDS, MAX_TOTAL_SOUND_BYTES,
    SAMPLE_RATE, SHORT_SOUND_FRAMES, SHORT_SOUND_SECONDS, decode_file, seconds_to_frames,
};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(0);

/// A temporary file removed on drop.
struct TempFile(PathBuf);

impl TempFile {
    fn with_bytes(extension: &str, bytes: &[u8]) -> Self {
        let path = std::env::temp_dir().join(format!(
            "fs-soundboard-{}-{}.{extension}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::write(&path, bytes).unwrap();
        Self(path)
    }
}

impl AsRef<Path> for TempFile {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn wav_bytes(rate: u32, channels: u16, samples: &[i16]) -> Vec<u8> {
    let data_bytes = (samples.len() * 2) as u32;
    let mut bytes = Vec::new();
    bytes.extend(b"RIFF");
    bytes.extend((36 + data_bytes).to_le_bytes());
    bytes.extend(b"WAVEfmt ");
    bytes.extend(16u32.to_le_bytes());
    bytes.extend(1u16.to_le_bytes());
    bytes.extend(channels.to_le_bytes());
    bytes.extend(rate.to_le_bytes());
    bytes.extend((rate * u32::from(channels) * 2).to_le_bytes());
    bytes.extend((channels * 2).to_le_bytes());
    bytes.extend(16u16.to_le_bytes());
    bytes.extend(b"data");
    bytes.extend(data_bytes.to_le_bytes());
    for sample in samples {
        bytes.extend(sample.to_le_bytes());
    }
    bytes
}

fn wav(rate: u32, channels: u16, samples: &[i16]) -> TempFile {
    TempFile::with_bytes("wav", &wav_bytes(rate, channels, samples))
}

fn sine(rate: u32, hz: f64, frames: usize) -> Vec<i16> {
    (0..frames)
        .map(|n| {
            (20_000.0 * (std::f64::consts::TAU * hz * n as f64 / f64::from(rate)).sin()) as i16
        })
        .collect()
}

fn rms(frames: &[[f32; 2]]) -> f32 {
    let sum: f32 = frames.iter().map(|frame| frame[0] * frame[0]).sum();
    (sum / frames.len() as f32).sqrt()
}

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

#[test]
fn limits_have_the_documented_values() {
    assert_eq!(SAMPLE_RATE, 48_000);
    assert_eq!(SHORT_SOUND_SECONDS, 60);
    assert_eq!(SHORT_SOUND_FRAMES, 2_880_000);
    assert_eq!(MAX_SOUND_SECONDS, 15 * 60);
    assert_eq!(MAX_SOUND_FRAMES, 43_200_000);
    assert_eq!(MAX_TOTAL_SOUND_BYTES, 1024 * 1024 * 1024);
    assert_eq!(MAX_FILE_BYTES, 512 * 1024 * 1024);
    assert_eq!(seconds_to_frames(0.5), 24_000);
    assert_eq!(seconds_to_frames(-1.0), 0);
    assert_eq!(seconds_to_frames(f64::NAN), 0);
}

#[test]
fn stereo_wav_at_the_engine_rate_is_copied_exactly() {
    let file = wav(48_000, 2, &[16_384, -16_384, 8_192, -8_192]);
    let audio = decode_file(&file).unwrap();
    assert_eq!(audio.frames(), &[[0.5, -0.5], [0.25, -0.25]]);
    assert_eq!(audio.len_frames(), 2);
    assert!(!audio.is_empty());
}

#[test]
fn mono_wav_is_duplicated_on_both_channels() {
    let file = wav(48_000, 1, &[16_384, -8_192, 0]);
    let audio = decode_file(&file).unwrap();
    assert_eq!(audio.frames(), &[[0.5, 0.5], [-0.25, -0.25], [0.0, 0.0]]);
}

#[test]
fn upsampling_doubles_the_length_and_keeps_the_tone() {
    let file = wav(24_000, 1, &sine(24_000, 1_000.0, 4_800));
    let audio = decode_file(&file).unwrap();
    assert_eq!(audio.len_frames(), 9_600);
    let middle = &audio.frames()[200..audio.len_frames() - 200];
    let level = rms(middle);
    assert!((0.42..0.45).contains(&level), "RMS {level}");
}

#[test]
fn downsampling_keeps_a_passband_tone_and_rejects_one_above_nyquist() {
    let kept = decode_file(wav(96_000, 1, &sine(96_000, 1_000.0, 9_600))).unwrap();
    assert_eq!(kept.len_frames(), 4_800);
    let level = rms(&kept.frames()[200..4_600]);
    assert!((0.42..0.45).contains(&level), "passband RMS {level}");

    let rejected = decode_file(wav(96_000, 1, &sine(96_000, 30_000.0, 9_600))).unwrap();
    let level = rms(&rejected.frames()[200..4_600]);
    assert!(level < 0.02, "aliased RMS {level}");
}

#[test]
fn non_integer_ratios_give_the_expected_length() {
    let audio = decode_file(wav(44_100, 1, &sine(44_100, 440.0, 44_100))).unwrap();
    assert_eq!(audio.len_frames(), 48_000);
    let audio = decode_file(wav(88_200, 1, &sine(88_200, 440.0, 88_200))).unwrap();
    assert_eq!(audio.len_frames(), 48_000);
}

#[test]
fn committed_fixtures_are_tiny_decodable_tones() {
    for name in ["tone.mp3", "tone.ogg", "tone.flac"] {
        let path = fixture(name);
        assert!(
            fs::metadata(&path).unwrap().len() < 16 * 1024,
            "{name} is not tiny"
        );
        let audio = decode_file(&path).unwrap();
        let frames = audio.frames();
        assert!(
            (3_500..=7_000).contains(&frames.len()),
            "{name}: {}",
            frames.len()
        );
        assert!(
            frames
                .iter()
                .all(|frame| frame[0].is_finite() && frame[1].is_finite())
        );
        assert!(frames.iter().any(|frame| frame[0].abs() > 0.02));
        // A synthetic tone is periodic: a few zero crossings, not noise.
        let crossings = frames
            .windows(2)
            .filter(|pair| (pair[0][0] < 0.0) != (pair[1][0] < 0.0))
            .count();
        assert!(
            crossings > 4 && crossings < frames.len() / 4,
            "{name}: {crossings}"
        );
    }
}

#[test]
fn a_file_of_the_wrong_format_is_unsupported() {
    let file = TempFile::with_bytes("wav", b"this is not an audio file, just some text");
    assert_eq!(decode_file(&file).unwrap_err(), DecodeError::Unsupported);
}

#[test]
fn a_missing_file_is_unreadable() {
    let missing = std::env::temp_dir().join("fs-soundboard-does-not-exist.wav");
    assert!(matches!(
        decode_file(missing),
        Err(DecodeError::Unreadable(_))
    ));
}

#[test]
fn an_empty_file_is_rejected() {
    let file = TempFile::with_bytes("wav", b"");
    assert!(decode_file(&file).is_err());
}

#[test]
fn a_wav_without_audio_is_empty() {
    assert_eq!(
        decode_file(wav(48_000, 1, &[])).unwrap_err(),
        DecodeError::Empty
    );
}

#[test]
fn a_clip_shorter_than_one_output_frame_is_empty() {
    assert_eq!(
        decode_file(wav(192_000, 1, &[1])).unwrap_err(),
        DecodeError::Empty
    );
}

#[test]
fn a_truncated_wav_is_unreadable_rather_than_partially_loaded() {
    let mut bytes = wav_bytes(48_000, 1, &vec![1_000; 10_000]);
    bytes.truncate(bytes.len() - 100);
    let file = TempFile::with_bytes("wav", &bytes);
    assert!(matches!(
        decode_file(&file),
        Err(DecodeError::Unreadable(_))
    ));
}

#[test]
fn a_wav_cut_short_with_a_consistent_riff_size_is_rejected_or_shorter() {
    let mut bytes = wav_bytes(48_000, 1, &vec![1_000; 10_000]);
    bytes.truncate(bytes.len() - 100);
    let riff_size = (bytes.len() - 8) as u32;
    bytes[4..8].copy_from_slice(&riff_size.to_le_bytes());
    let file = TempFile::with_bytes("wav", &bytes);
    match decode_file(&file) {
        Err(_) => {}
        Ok(audio) => assert!(audio.len_frames() < 10_000),
    }
}

#[test]
fn truncated_compressed_files_never_yield_garbage() {
    for name in ["tone.mp3", "tone.ogg", "tone.flac"] {
        let full = decode_file(fixture(name)).unwrap();
        let bytes = fs::read(fixture(name)).unwrap();
        let extension = name.rsplit('.').next().unwrap();
        for keep in [bytes.len() / 2, bytes.len() * 3 / 4] {
            let file = TempFile::with_bytes(extension, &bytes[..keep]);
            match decode_file(&file) {
                Err(_) => {}
                Ok(audio) => {
                    assert!(audio.len_frames() < full.len_frames(), "{name} at {keep}");
                    assert!(
                        audio
                            .frames()
                            .iter()
                            .all(|frame| frame[0].is_finite() && frame[1].is_finite())
                    );
                }
            }
        }
    }
}

#[test]
fn a_sound_over_the_duration_limit_is_too_long() {
    let rate = 8_000;
    let frames = rate as usize * (MAX_SOUND_SECONDS as usize + 1);
    let file = wav(rate, 1, &vec![0; frames]);
    assert_eq!(decode_file(&file).unwrap_err(), DecodeError::TooLong);
}

#[test]
fn a_sound_longer_than_the_short_threshold_is_accepted() {
    let rate = 8_000;
    let frames = rate as usize * (SHORT_SOUND_SECONDS as usize + 1);
    let file = wav(rate, 1, &vec![100; frames]);
    let audio = decode_file(&file).unwrap();
    assert!(audio.len_frames() > SHORT_SOUND_FRAMES);
}

#[test]
fn a_sound_exactly_at_the_duration_limit_is_accepted() {
    let rate = 8_000;
    let frames = rate as usize * MAX_SOUND_SECONDS as usize;
    let file = wav(rate, 1, &vec![100; frames]);
    let audio = decode_file(&file).unwrap();
    assert_eq!(audio.len_frames(), MAX_SOUND_FRAMES);
}

#[test]
fn more_than_two_channels_is_unsupported() {
    let file = wav(48_000, 3, &[0; 30]);
    assert_eq!(decode_file(&file).unwrap_err(), DecodeError::Unsupported);
}

#[test]
fn errors_have_readable_messages() {
    assert!(DecodeError::TooLong.to_string().contains("duration"));
    assert!(
        DecodeError::Unreadable("x".into())
            .to_string()
            .contains('x')
    );
}

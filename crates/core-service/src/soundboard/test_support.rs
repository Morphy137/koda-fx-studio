//! Helpers shared by the soundboard tests.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const TEST_RATE: u32 = 48_000;
const TEST_SAMPLE: i16 = 8_000;
const WAIT_LIMIT: Duration = Duration::from_secs(20);
const WAIT_STEP: Duration = Duration::from_millis(5);

/// A mono 16-bit WAV file of `frames` frames of constant level at the engine rate.
pub(crate) fn wav_bytes(frames: u32) -> Vec<u8> {
    wav_bytes_at(TEST_RATE, frames)
}

/// A mono 16-bit WAV file of `frames` frames of constant level at `rate`.
pub(crate) fn wav_bytes_at(rate: u32, frames: u32) -> Vec<u8> {
    let data_len = frames * 2;
    let mut bytes = Vec::new();
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(36 + data_len).to_le_bytes());
    bytes.extend_from_slice(b"WAVEfmt ");
    bytes.extend_from_slice(&16u32.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&rate.to_le_bytes());
    bytes.extend_from_slice(&(rate * 2).to_le_bytes());
    bytes.extend_from_slice(&2u16.to_le_bytes());
    bytes.extend_from_slice(&16u16.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&data_len.to_le_bytes());
    for _ in 0..frames {
        bytes.extend_from_slice(&TEST_SAMPLE.to_le_bytes());
    }
    bytes
}

/// Writes a WAV file of `frames` frames into `dir` and returns its path.
pub(crate) fn write_wav(dir: &Path, name: &str, frames: u32) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, wav_bytes(frames)).expect("write the test wav");
    path
}

/// Writes a WAV file of `frames` frames at `rate` into `dir` and returns its path.
pub(crate) fn write_wav_at(dir: &Path, name: &str, rate: u32, frames: u32) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, wav_bytes_at(rate, frames)).expect("write the test wav");
    path
}

/// Calls `step` until it returns true or the wait limit passes; returns whether it did.
pub(crate) fn wait_until(mut step: impl FnMut() -> bool) -> bool {
    let start = Instant::now();
    while start.elapsed() < WAIT_LIMIT {
        if step() {
            return true;
        }
        std::thread::sleep(WAIT_STEP);
    }
    false
}

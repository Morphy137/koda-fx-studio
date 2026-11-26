//! Live check of the echo reference path on a real PC: process loopback (excluding this test's
//! process tree) → ring → aligner → AEC3 state. Run by hand:
//!
//! ```powershell
//! cargo test -p fs-core-service --test echo_reference_live -- --ignored --nocapture
//! ```
//!
//! It plays a quiet 2 s tone through the default output from a process created by WMI, so the
//! player is outside this test's process tree (a child process would be excluded from the
//! loopback like Koda FX's own monitor is). No microphone is opened: the test only proves that
//! what the PC plays reaches the canceller in real time and drives its state.

use std::io::Write;
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use fs_audio_engine::{ReferenceCapture, ReferenceCaptureState, ReferenceSink};
use fs_dsp::processor::{AudioBuffer, ProcessSpec, Processor};
use fs_echo_cancel::{EchoCancelState, EchoCanceller, ReferenceProducer};

const SAMPLE_RATE: u32 = 48_000;
const BLOCK: usize = 480;
const TONE_SECONDS: u32 = 2;
/// −26 dBFS: audible but quiet.
const TONE_AMPLITUDE: f32 = 0.05;

/// Forwards to the canceller's ring and flags packets dominated by the 440 Hz test tone.
struct Sink {
    producer: ReferenceProducer,
    tone_heard: Arc<AtomicBool>,
}

/// Share of a packet's power at 440 Hz (single-bin DFT, mono downmix).
fn tone_share(samples: &[f32], channels: usize) -> f32 {
    let step = std::f32::consts::TAU * 440.0 / SAMPLE_RATE as f32;
    let (mut re, mut im, mut energy) = (0.0_f32, 0.0_f32, 0.0_f32);
    let frames = samples.len() / channels;
    for (index, frame) in samples.chunks_exact(channels).enumerate() {
        let mono = frame.iter().sum::<f32>() / channels as f32;
        re += mono * (step * index as f32).cos();
        im -= mono * (step * index as f32).sin();
        energy += mono * mono;
    }
    if energy < 1e-6 || frames == 0 {
        return 0.0;
    }
    // A pure sine of amplitude A over N samples gives |X|² = (A·N/2)² and energy A²·N/2.
    (re * re + im * im) / (energy * frames as f32 / 2.0)
}

impl ReferenceSink for Sink {
    fn push_interleaved(&mut self, samples: &[f32], channels: usize) {
        if tone_share(samples, channels) > 0.5 {
            self.tone_heard.store(true, Ordering::Relaxed);
        }
        self.producer.push_interleaved(samples, channels);
    }
    fn push_silence(&mut self, frames: usize) {
        self.producer.push_silence(frames);
    }
    fn set_stream_open(&mut self, open: bool) {
        self.producer.set_stream_open(open);
    }
}

fn write_tone_wav(path: &std::path::Path) {
    let frames = SAMPLE_RATE * TONE_SECONDS;
    let data_bytes = frames * 2;
    let mut file = std::fs::File::create(path).expect("create wav");
    let mut header = Vec::new();
    header.extend_from_slice(b"RIFF");
    header.extend_from_slice(&(36 + data_bytes).to_le_bytes());
    header.extend_from_slice(b"WAVEfmt ");
    header.extend_from_slice(&16u32.to_le_bytes());
    header.extend_from_slice(&1u16.to_le_bytes());
    header.extend_from_slice(&1u16.to_le_bytes());
    header.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    header.extend_from_slice(&(SAMPLE_RATE * 2).to_le_bytes());
    header.extend_from_slice(&2u16.to_le_bytes());
    header.extend_from_slice(&16u16.to_le_bytes());
    header.extend_from_slice(b"data");
    header.extend_from_slice(&data_bytes.to_le_bytes());
    for index in 0..frames {
        let t = index as f32 / SAMPLE_RATE as f32;
        let sample = TONE_AMPLITUDE * (std::f32::consts::TAU * 440.0 * t).sin();
        header.extend_from_slice(&((sample * 32_767.0) as i16).to_le_bytes());
    }
    file.write_all(&header).expect("write wav");
}

fn play_outside_this_process_tree(path: &std::path::Path) {
    let player = format!(
        "powershell -NoProfile -Command \"(New-Object Media.SoundPlayer '{}').PlaySync()\"",
        path.display()
    );
    let status = Command::new("powershell")
        .args([
            "-NoProfile",
            "-Command",
            &format!(
                "Invoke-CimMethod -ClassName Win32_Process -MethodName Create -Arguments @{{CommandLine='{}'}} | Out-Null",
                player.replace('\'', "''")
            ),
        ])
        .status()
        .expect("start the player through WMI");
    assert!(status.success());
}

#[test]
#[ignore = "plays a tone and opens the Windows process loopback"]
fn the_pc_output_drives_the_echo_canceller() {
    let mut canceller = EchoCanceller::new();
    let producer = canceller.take_reference_producer().expect("producer");
    canceller.prepare(&ProcessSpec {
        sample_rate: SAMPLE_RATE as f32,
        max_block_frames: BLOCK,
        channels: 1,
    });
    let params = canceller.params();
    let tone_heard = Arc::new(AtomicBool::new(false));
    let capture = ReferenceCapture::start(Sink {
        producer,
        tone_heard: Arc::clone(&tone_heard),
    })
    .unwrap_or_else(|_| panic!("spawn"));
    let status = Arc::clone(capture.status());

    let wav = std::env::temp_dir().join("koda-fx-aec-live-tone.wav");
    write_tone_wav(&wav);

    let mut buffer = AudioBuffer::new(1, BLOCK);
    let started = Instant::now();
    let mut next_block = started;
    let mut player = None;
    let mut first_cancelling: Option<Duration> = None;
    let mut states = Vec::new();
    while started.elapsed() < Duration::from_secs(7) {
        if player.is_none() && started.elapsed() > Duration::from_secs(1) {
            // Starting the player takes a second or two; keep the audio loop on time meanwhile.
            let wav = wav.clone();
            player = Some(std::thread::spawn(move || {
                play_outside_this_process_tree(&wav)
            }));
        }
        buffer.set_frames(BLOCK);
        buffer.clear();
        canceller.process(&mut buffer);
        let state = params.state();
        if state == EchoCancelState::Cancelling && first_cancelling.is_none() {
            first_cancelling = Some(started.elapsed());
        }
        if states.last() != Some(&state) {
            states.push(state);
        }
        next_block += Duration::from_millis(10);
        if let Some(wait) = next_block.checked_duration_since(Instant::now()) {
            std::thread::sleep(wait);
        }
    }
    if let Some(player) = player {
        player.join().expect("player thread");
    }
    let reference = params.reference_status();
    println!(
        "loopback {:?} (streams opened {}, gaps filled {}, last error 0x{:08X})",
        status.state(),
        status.streams_opened(),
        status.gaps_filled(),
        status.last_error_hresult()
    );
    println!(
        "ring: dropped {} frames, {} underruns; canceller states {:?}; cancelling from {:?}",
        reference.dropped_frames(),
        reference.underruns(),
        states,
        first_cancelling
    );
    assert_eq!(status.state(), ReferenceCaptureState::Running);
    capture.stop();
    let _ = std::fs::remove_file(&wav);
    println!(
        "440 Hz tone heard in the reference: {}",
        tone_heard.load(Ordering::Relaxed)
    );
    assert!(
        tone_heard.load(Ordering::Relaxed),
        "the tone played by another process never reached the reference"
    );
    assert!(
        first_cancelling.is_some(),
        "the reference never drove the canceller: {states:?}"
    );
}

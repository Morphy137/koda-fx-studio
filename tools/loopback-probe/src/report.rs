//! Console output of the probe (main thread only).

use std::time::Duration;

use crate::capture::{StreamInfo, WAIT_FAILED_MARKER};
use crate::com::HUNDRED_NS_PER_SECOND;
use crate::error::hresult_hex;
use crate::format::CaptureFormat;
use crate::levels::{is_non_silent, to_dbfs};
use crate::sessions::EndpointSessions;
use crate::stats::{IntervalLevels, StatsSnapshot, TIMESTAMP_GAP_TOLERANCE_HNS};

const MILLISECONDS_PER_SECOND: f64 = 1_000.0;

pub fn hns_to_ms(hns: f64) -> f64 {
    // u64 -> f64 conversion is exact for every value used here.
    hns * MILLISECONDS_PER_SECOND / HUNDRED_NS_PER_SECOND as f64
}

pub fn frames_to_ms(frames: f64, sample_rate: u32) -> f64 {
    frames * MILLISECONDS_PER_SECOND / f64::from(sample_rate)
}

fn dbfs_label(linear: f64) -> String {
    format!("{:7.1} dBFS", to_dbfs(linear))
}

// ----- sessions ------------------------------------------------------------------------------

pub fn print_sessions(groups: &[EndpointSessions]) {
    for group in groups {
        let marker = if group.endpoint.is_default {
            " (default)"
        } else {
            ""
        };
        println!("Render endpoint: {}{marker}", group.endpoint.name);
        if group.sessions.is_empty() {
            println!("  (no audio sessions)");
            println!();
            continue;
        }
        println!(
            "  {:>7}  {:<28} {:<9} {:>12}  Session name",
            "PID", "Process", "State", "Peak"
        );
        for session in &group.sessions {
            let peak = session
                .peak
                .map_or_else(|| "n/a".to_owned(), |peak| dbfs_label(f64::from(peak)));
            println!(
                "  {:>7}  {:<28} {:<9} {:>12}  {}",
                session.pid,
                session.process_label(),
                session.state_label(),
                peak,
                session.display_name
            );
        }
        println!();
    }
}

// ----- capture -------------------------------------------------------------------------------

pub fn print_stream_info(info: &StreamInfo, format: CaptureFormat) {
    println!(
        "Stream: flags 0x{:08X}, buffer {} frames ({:.1} ms)",
        info.stream_flags,
        info.buffer_frames,
        frames_to_ms(f64::from(info.buffer_frames), format.sample_rate)
    );
    match &info.device_period {
        Ok((default, minimum)) => println!(
            "  GetDevicePeriod: default {:.2} ms, minimum {:.2} ms",
            hns_to_ms(*default as f64),
            hns_to_ms(*minimum as f64)
        ),
        Err(error) => println!("  GetDevicePeriod: not supported ({error})"),
    }
    match &info.stream_latency {
        Ok(latency) => println!("  GetStreamLatency: {:.2} ms", hns_to_ms(*latency as f64)),
        Err(error) => println!("  GetStreamLatency: not supported ({error})"),
    }
    match &info.mmcss {
        Ok(()) => println!("  MMCSS: capture thread registered as \"Pro Audio\""),
        Err(error) => println!("  MMCSS: registration failed ({error})"),
    }
}

pub fn print_interval(second: u32, interval: &IntervalLevels) {
    println!(
        "  t={second:>3}s  frames {:>7}  packets {:>4}  peak {}  rms {}",
        interval.frames,
        interval.packets,
        dbfs_label(f64::from(interval.peak)),
        dbfs_label(interval.rms)
    );
}

/// End-of-capture figures derived from the final statistics.
#[derive(Debug, Clone, Copy)]
pub struct CaptureSummary {
    pub snapshot: StatsSnapshot,
    pub elapsed: Duration,
    pub format: CaptureFormat,
}

impl CaptureSummary {
    pub fn effective_sample_rate(&self) -> Option<f64> {
        let seconds = self.elapsed.as_secs_f64();
        // Precision loss is irrelevant at probe scale.
        (seconds > 0.0).then(|| self.snapshot.frames as f64 / seconds)
    }

    pub fn captured_audio(&self) -> bool {
        is_non_silent(self.snapshot.overall_peak)
    }
}

pub fn print_summary(summary: &CaptureSummary) {
    let snapshot = &summary.snapshot;
    let rate = summary.format.sample_rate;
    println!("Summary:");
    println!(
        "  total frames      {} in {:.3} s ({} packets)",
        snapshot.frames,
        summary.elapsed.as_secs_f64(),
        snapshot.packets
    );
    match summary.effective_sample_rate() {
        Some(observed) => println!("  effective rate    {observed:.0} Hz (requested {rate} Hz)"),
        None => println!("  effective rate    n/a"),
    }
    println!(
        "  overall peak      {}   overall rms {}",
        dbfs_label(f64::from(snapshot.overall_peak)),
        dbfs_label(snapshot.rms(summary.format.channels))
    );
    println!(
        "  non-silent audio  {}",
        if summary.captured_audio() {
            "YES"
        } else {
            "no"
        }
    );
    print_packet_sizes(snapshot, rate);
    print_latency(snapshot);
    println!(
        "  wake-ups          {} ({} without data, {} event timeouts)",
        snapshot.wakeups, snapshot.empty_wakeups, snapshot.wait_timeouts
    );
    println!(
        "  packet flags      {} silent, {} discontinuity, {} timestamp error",
        snapshot.silent_packets, snapshot.discontinuities, snapshot.timestamp_errors
    );
    println!(
        "  position gaps     {} ({} frames skipped in total, largest {} frames = {:.1} ms)",
        snapshot.position_gaps,
        snapshot.position_gap_frames,
        snapshot.max_position_gap_frames,
        frames_to_ms(snapshot.max_position_gap_frames as f64, rate)
    );
    println!(
        "  timestamp gaps    {} ({:.1} ms missing in total, largest {:.1} ms; jitter under {:.0} ms ignored)",
        snapshot.timestamp_gaps,
        hns_to_ms(snapshot.timestamp_gap_hns as f64),
        hns_to_ms(snapshot.max_timestamp_gap_hns as f64),
        hns_to_ms(TIMESTAMP_GAP_TOLERANCE_HNS as f64)
    );
    if snapshot.frames_not_stored > 0 {
        println!(
            "  WAV buffer full   {} frames not stored",
            snapshot.frames_not_stored
        );
    }
    if let Some(code) = snapshot.stream_error {
        let origin = if code == WAIT_FAILED_MARKER {
            "WaitForSingleObject failed"
        } else {
            "WASAPI call failed"
        };
        println!(
            "  stream error      {origin}: HRESULT {}",
            hresult_hex(code)
        );
    }
}

fn print_packet_sizes(snapshot: &StatsSnapshot, sample_rate: u32) {
    let (Some(minimum), Some(mean)) = (snapshot.min_packet_frames, snapshot.mean_packet_frames())
    else {
        println!("  packet size       n/a (no packets)");
        return;
    };
    println!(
        "  packet size       min {minimum} / mean {mean:.1} / max {} frames ({:.2} / {:.2} / {:.2} ms)",
        snapshot.max_packet_frames,
        frames_to_ms(f64::from(minimum), sample_rate),
        frames_to_ms(mean, sample_rate),
        frames_to_ms(f64::from(snapshot.max_packet_frames), sample_rate)
    );
}

fn print_latency(snapshot: &StatsSnapshot) {
    let (Some(minimum), Some(mean)) = (snapshot.latency_min_hns, snapshot.mean_latency_hns())
    else {
        println!("  read latency      n/a");
        return;
    };
    println!(
        "  read latency      min {:.2} / mean {:.2} / max {:.2} ms (packet QPC timestamp -> GetBuffer return)",
        hns_to_ms(minimum as f64),
        hns_to_ms(mean),
        hns_to_ms(snapshot.latency_max_hns as f64)
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::format::SampleFormat;

    #[test]
    fn unit_conversions() {
        assert!((hns_to_ms(200_000.0) - 20.0).abs() < 1e-12);
        assert!((frames_to_ms(480.0, 48_000) - 10.0).abs() < 1e-12);
    }

    #[test]
    fn effective_rate_and_silence_verdict() {
        let summary = CaptureSummary {
            snapshot: StatsSnapshot {
                frames: 96_000,
                overall_peak: 0.2,
                ..StatsSnapshot::default()
            },
            elapsed: Duration::from_secs(2),
            format: CaptureFormat::stereo(SampleFormat::Float32, 48_000),
        };
        assert_eq!(summary.effective_sample_rate(), Some(48_000.0));
        assert!(summary.captured_audio());

        let silent = CaptureSummary {
            snapshot: StatsSnapshot::default(),
            elapsed: Duration::ZERO,
            ..summary
        };
        assert_eq!(silent.effective_sample_rate(), None);
        assert!(!silent.captured_audio());
    }
}

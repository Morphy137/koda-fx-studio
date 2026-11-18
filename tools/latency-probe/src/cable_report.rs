//! Text output of the `cable-loop` command: the timing-method explanation, one line per click and
//! the final summary.

use crate::click::{
    CLICK_LENGTH_FRAMES, ClickDelay, DETECTION_THRESHOLD, DelayStats, Pairing, delay_stats,
};
use crate::report::{format_average_frames, format_frames};
use crate::stream::StreamReport;
use crate::units::frames_to_ms;

fn format_signed_frames(frames: i64, sample_rate: u32) -> String {
    format!(
        "{frames} fr ({:.3} ms)",
        frames_to_ms(frames as f64, sample_rate)
    )
}

/// Explains how the two timestamps are obtained and how far they can be trusted.
pub fn format_method(render: &StreamReport, capture: &StreamReport) -> String {
    let sample_rate = capture.format.sample_rate;
    [
        "Timing method (common clock: QueryPerformanceCounter, 100-ns units):".to_owned(),
        "  render side:  QPC read when each buffer is handed to WASAPI (just before ReleaseBuffer) \
         plus the click's frame offset inside that buffer = write position."
            .to_owned(),
        "  capture side: the QPC position WASAPI returns with each packet \
         (IAudioCaptureClient::GetBuffer, time of the packet's first frame) plus the detected \
         sample's offset inside the packet. If the driver flags that timestamp as invalid, the QPC \
         at GetBuffer minus the packet duration is used instead; the summary counts both cases."
            .to_owned(),
        format!(
            "  detection:    first sample whose magnitude exceeds {DETECTION_THRESHOLD} on any channel \
             (click = {CLICK_LENGTH_FRAMES} frames at 0.8 on every channel, one per second)."
        ),
        format!(
            "  expected error: about one buffer period: render period {}, capture period {} \
             (the hand-off time only says when audio was queued, and the capture timestamp is \
             only as precise as the driver's packet clock).",
            format_frames(render.period_frames, sample_rate),
            format_frames(capture.period_frames, sample_rate),
        ),
        "  two figures per click: A) write position -> detection, which includes the audio already \
         queued in our own render buffer; B) scheduled play-out (write position + queued padding) \
         -> detection, which is the render engine + cable + capture engine and the figure to use \
         as the cable's delay."
            .to_owned(),
    ]
    .join("\n")
}

/// One line per paired click.
pub fn format_click_line(delay: &ClickDelay, sample_rate: u32) -> String {
    format!(
        "click {:>3}: A write->detect {} | queued ahead {} fr | B play-out->detect {}",
        delay.index + 1,
        format_signed_frames(delay.from_write_frames, sample_rate),
        delay.padding_frames,
        format_signed_frames(delay.from_play_frames, sample_rate),
    )
}

fn stats_line(label: &str, stats: Option<DelayStats>, sample_rate: u32) -> String {
    let Some(stats) = stats else {
        return format!("{label} no click was paired");
    };
    format!(
        "{label} min {} | avg {} | max {}  ({} clicks)",
        format_signed_frames(stats.min_frames, sample_rate),
        format_average_frames(stats.average_frames, sample_rate),
        format_signed_frames(stats.max_frames, sample_rate),
        stats.count,
    )
}

/// Inputs of the final summary.
pub struct CableLoopSummary<'a> {
    pub sample_rate: u32,
    pub elapsed_seconds: f64,
    pub clicks_written: usize,
    pub pairing: &'a Pairing,
    pub packets_with_qpc: u64,
    pub packets_with_fallback: u64,
    pub silent_flagged_packets: u64,
    pub discontinuities: u64,
    pub dropped_events: u64,
}

pub fn format_summary(summary: &CableLoopSummary<'_>) -> String {
    let pairing = summary.pairing;
    let from_write: Vec<i64> = pairing
        .delays
        .iter()
        .map(|delay| delay.from_write_frames)
        .collect();
    let from_play: Vec<i64> = pairing
        .delays
        .iter()
        .map(|delay| delay.from_play_frames)
        .collect();
    let rate = summary.sample_rate;
    [
        format!("=== cable-loop results after {:.1} s ===", summary.elapsed_seconds),
        format!(
            "clicks written: {}   paired: {}   lost: {}   spurious detections: {}",
            summary.clicks_written,
            pairing.delays.len(),
            pairing.lost_clicks.len(),
            pairing.spurious_detections
        ),
        stats_line(
            "A) write position -> detection (includes our render queue):",
            delay_stats(&from_write),
            rate,
        ),
        stats_line(
            "B) scheduled play-out -> detection (cable + engines):      ",
            delay_stats(&from_play),
            rate,
        ),
        format!(
            "capture timestamps: {} packets used the driver's QPC position, {} used the GetBuffer-time fallback",
            summary.packets_with_qpc, summary.packets_with_fallback
        ),
        format!(
            "packets flagged silent: {}   capture discontinuities: {}   events dropped (queue full): {}",
            summary.silent_flagged_packets, summary.discontinuities, summary.dropped_events
        ),
    ]
    .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flow::Flow;
    use crate::format::StreamFormat;
    use crate::stream::PeriodSource;

    const SAMPLE_RATE: u32 = 48_000;

    fn report(flow: Flow, period_frames: u32) -> StreamReport {
        StreamReport {
            flow,
            device_name: "CABLE".to_owned(),
            format: StreamFormat::f32(SAMPLE_RATE, 2, 3),
            needs_conversion: false,
            low_latency: false,
            buffer_frames: 1_056,
            period_frames,
            period_source: PeriodSource::EngineCurrent,
            stream_latency_hns: 0,
            mmcss_registered: true,
            exclusive: None,
        }
    }

    fn delay(index: usize, from_write: i64, from_play: i64) -> ClickDelay {
        ClickDelay {
            index,
            padding_frames: 480,
            from_write_frames: from_write,
            from_play_frames: from_play,
        }
    }

    #[test]
    fn method_names_the_clock_both_sides_and_the_error() {
        let text = format_method(&report(Flow::Render, 480), &report(Flow::Capture, 128));
        assert!(text.contains("QueryPerformanceCounter"));
        assert!(text.contains("ReleaseBuffer"));
        assert!(text.contains("GetBuffer"));
        assert!(
            text.contains("render period 480 fr (10.000 ms), capture period 128 fr (2.667 ms)")
        );
        assert!(text.contains("B) scheduled play-out"));
    }

    #[test]
    fn click_line_shows_both_figures() {
        let line = format_click_line(&delay(2, 1_680, 1_200), SAMPLE_RATE);
        assert!(line.starts_with("click   3:"));
        assert!(line.contains("A write->detect 1680 fr (35.000 ms)"));
        assert!(line.contains("queued ahead 480 fr"));
        assert!(line.contains("B play-out->detect 1200 fr (25.000 ms)"));
    }

    #[test]
    fn summary_reports_min_avg_max_for_both_figures() {
        let pairing = Pairing {
            delays: vec![
                delay(0, 1_000, 500),
                delay(1, 1_200, 700),
                delay(2, 1_400, 900),
            ],
            lost_clicks: vec![3],
            spurious_detections: 1,
        };
        let text = format_summary(&CableLoopSummary {
            sample_rate: SAMPLE_RATE,
            elapsed_seconds: 11.0,
            clicks_written: 4,
            pairing: &pairing,
            packets_with_qpc: 100,
            packets_with_fallback: 0,
            silent_flagged_packets: 0,
            discontinuities: 0,
            dropped_events: 0,
        });
        assert!(text.contains("clicks written: 4   paired: 3   lost: 1   spurious detections: 1"));
        assert!(text.contains(
            "min 1000 fr (20.833 ms) | avg 1200.0 fr (25.000 ms) | max 1400 fr (29.167 ms)"
        ));
        assert!(text.contains(
            "min 500 fr (10.417 ms) | avg 700.0 fr (14.583 ms) | max 900 fr (18.750 ms)"
        ));
        assert!(text.contains("100 packets used the driver's QPC position, 0 used"));
    }

    #[test]
    fn summary_without_pairs_says_so() {
        let pairing = Pairing::default();
        let text = format_summary(&CableLoopSummary {
            sample_rate: SAMPLE_RATE,
            elapsed_seconds: 1.0,
            clicks_written: 0,
            pairing: &pairing,
            packets_with_qpc: 0,
            packets_with_fallback: 0,
            silent_flagged_packets: 0,
            discontinuities: 0,
            dropped_events: 0,
        });
        assert!(text.contains("no click was paired"));
    }
}

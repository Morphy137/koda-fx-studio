//! Text formatting of the stream setup, the per-second ticks and the final summary.
//!
//! All functions are pure (they only build strings) so they can be unit-tested.

use crate::exclusive::{ExclusiveReport, format_probe_lines};
use crate::queue_policy::target_padding_frames;
use crate::stats::{LatencyEstimate, StatsSnapshot, linear_slope};
use crate::stream::StreamReport;
use crate::units::{frames_to_ms, hns_to_ms};

/// Sub-10 ms threshold of the default shared-mode engine period.
pub const DEFAULT_ENGINE_PERIOD_MS: f64 = 10.0;

pub fn format_milliseconds(milliseconds: f64) -> String {
    format!("{milliseconds:.3} ms")
}

pub fn format_hns_as_ms(hns: i64) -> String {
    format_milliseconds(hns_to_ms(hns))
}

/// "480 fr (10.000 ms)".
pub fn format_frames(frames: u32, sample_rate: u32) -> String {
    format!(
        "{frames} fr ({})",
        format_milliseconds(frames_to_ms(f64::from(frames), sample_rate))
    )
}

/// "480.3 fr (10.006 ms)" for fractional averages.
pub fn format_average_frames(frames: f64, sample_rate: u32) -> String {
    format!(
        "{frames:.1} fr ({})",
        format_milliseconds(frames_to_ms(frames, sample_rate))
    )
}

/// Verdict on whether the engine accepts shared-mode periods below the 10 ms default.
pub fn sub_10ms_verdict(minimum_period_frames: u32, sample_rate: u32) -> String {
    let minimum_ms = frames_to_ms(f64::from(minimum_period_frames), sample_rate);
    if minimum_ms < DEFAULT_ENGINE_PERIOD_MS {
        format!(
            "YES, shared mode can go below 10 ms (minimum {})",
            format_milliseconds(minimum_ms)
        )
    } else {
        format!(
            "NO, minimum shared-mode period is {}",
            format_milliseconds(minimum_ms)
        )
    }
}

fn mode_label(report: &StreamReport) -> &'static str {
    if report.exclusive.is_some() {
        "EXCLUSIVE, event-driven (bypasses the Windows audio engine)"
    } else if report.low_latency {
        "shared, event-driven, IAudioClient3 low-latency"
    } else {
        "shared, event-driven, regular Initialize"
    }
}

fn format_label(report: &StreamReport) -> String {
    match &report.exclusive {
        Some(exclusive) => format!(
            "{} (device format; internal f32 frames are converted in the render loop)",
            exclusive
                .sample_format
                .describe(report.format.sample_rate, report.format.channels)
        ),
        None => report.format.describe(),
    }
}

fn conversion_label(report: &StreamReport) -> &'static str {
    if report.exclusive.is_some() {
        "none (exclusive mode has no engine, so no sample-rate conversion either)"
    } else if report.needs_conversion {
        "yes (AUTOCONVERTPCM | SRC_DEFAULT_QUALITY)"
    } else {
        "no"
    }
}

/// Extra lines of an exclusive stream: the format probe, the device periods and the buffer request.
fn exclusive_lines(report: &StreamReport, exclusive: &ExclusiveReport) -> Vec<String> {
    let mut lines = vec!["  exclusive format probe (IsFormatSupported):".to_owned()];
    lines.extend(
        format_probe_lines(
            &exclusive.probes,
            report.format.sample_rate,
            report.format.channels,
        )
        .into_iter()
        .map(|line| format!("  {line}")),
    );
    lines.push(format!(
        "  device period:      default {} | minimum {}",
        format_hns_as_ms(exclusive.device_default_period_hns),
        format_hns_as_ms(exclusive.device_minimum_period_hns)
    ));
    let alignment = if exclusive.realigned {
        " (re-aligned and retried after AUDCLNT_E_BUFFER_SIZE_NOT_ALIGNED)"
    } else {
        ""
    };
    lines.push(format!(
        "  requested buffer:   {}{alignment}",
        format_hns_as_ms(exclusive.requested_duration_hns)
    ));
    lines
}

pub fn format_stream_report(report: &StreamReport) -> String {
    let sample_rate = report.format.sample_rate;
    let mmcss = if report.mmcss_registered {
        "registered (Pro Audio)"
    } else {
        "NOT registered (AvSetMmThreadCharacteristicsW failed)"
    };
    let mut lines = vec![
        format!("{} stream: {}", report.flow.label(), report.device_name),
        format!("  mode:               {}", mode_label(report)),
        format!("  stream format:      {}", format_label(report)),
        format!("  engine conversion:  {}", conversion_label(report)),
    ];
    if let Some(exclusive) = &report.exclusive {
        lines.extend(exclusive_lines(report, exclusive));
    }
    lines.extend([
        format!(
            "  buffer size:        {}",
            format_frames(report.buffer_frames, sample_rate)
        ),
        format!(
            "  period:             {} [{}]",
            format_frames(report.period_frames, sample_rate),
            report.period_source.label()
        ),
        format!(
            "  GetStreamLatency:   {}",
            format_hns_as_ms(report.stream_latency_hns)
        ),
        format!("  MMCSS:              {mmcss}"),
    ]);
    lines.join("\n")
}

/// One line printed every second while the probe runs.
pub fn format_tick_line(
    second: u32,
    snapshot: &StatsSnapshot,
    previous: &StatsSnapshot,
    sample_rate: u32,
) -> String {
    let fill = match snapshot.interval_average_fill(previous) {
        Some(average) => format_average_frames(average, sample_rate),
        None if snapshot.primed => "no sample this second".to_owned(),
        None => "priming (render waits for data)".to_owned(),
    };
    format!(
        "[{second:>3}s] ring fill avg {fill} | last {} fr | underruns {} | overruns {} | discontinuities {}",
        snapshot.fill_last,
        snapshot.underrun_events,
        snapshot.overrun_events,
        snapshot.capture_discontinuities
    )
}

/// Everything the final summary needs.
pub struct RunSummary<'a> {
    pub capture: &'a StreamReport,
    pub render: &'a StreamReport,
    pub snapshot: StatsSnapshot,
    /// Average ring fill of each full second, in frames.
    pub per_second_fill: &'a [f64],
    pub elapsed_seconds: f64,
    /// Render padding target the run was configured with, in device periods.
    pub render_periods: u32,
}

pub fn format_run_summary(summary: &RunSummary<'_>) -> String {
    let sample_rate = summary.capture.format.sample_rate;
    let snapshot = &summary.snapshot;
    let mut lines = vec![
        format!("=== Results after {:.1} s ===", summary.elapsed_seconds),
        format!(
            "frames captured: {}   frames rendered: {}",
            snapshot.frames_captured, snapshot.frames_rendered
        ),
    ];
    lines.extend(fill_lines(summary, sample_rate));
    lines.push(format!(
        "underruns: {} events, {} frames of silence inserted",
        snapshot.underrun_events, snapshot.underrun_frames
    ));
    lines.push(format!(
        "overruns:  {} events, {} frames dropped",
        snapshot.overrun_events, snapshot.overrun_frames
    ));
    lines.push(format!(
        "capture data discontinuities reported by WASAPI: {}",
        snapshot.capture_discontinuities
    ));
    lines.extend(drift_lines(summary, sample_rate));
    lines.extend(latency_lines(summary, sample_rate));
    lines.join("\n")
}

fn fill_lines(summary: &RunSummary<'_>, sample_rate: u32) -> Vec<String> {
    let Some(fill) = summary.snapshot.fill_summary() else {
        return vec![
            "ring fill: never sampled (the render thread was never primed: the ring never held one \
             capture period plus one render request)"
                .to_owned(),
        ];
    };
    let min = fill.min_frames as f64;
    let max = fill.max_frames as f64;
    vec![
        format!(
            "start-up backlog discarded when playback started: {}",
            format_frames(
                u32::try_from(summary.snapshot.startup_discarded_frames).unwrap_or(u32::MAX),
                sample_rate
            )
        ),
        format!(
            "ring fill sampled at each render write before reading ({} samples):",
            fill.samples
        ),
        format!("  min {}", format_average_frames(min, sample_rate)),
        format!(
            "  avg {}",
            format_average_frames(fill.average_frames, sample_rate)
        ),
        format!("  max {}", format_average_frames(max, sample_rate)),
    ]
}

fn drift_lines(summary: &RunSummary<'_>, sample_rate: u32) -> Vec<String> {
    let samples = summary.per_second_fill;
    let (Some(slope), Some(first), Some(last)) =
        (linear_slope(samples), samples.first(), samples.last())
    else {
        return vec![
            "ring-fill drift: not enough full seconds to estimate (run at least 3 s)".to_owned(),
        ];
    };
    let mut lines = vec![
        format!(
            "ring-fill drift: {slope:+.2} frames/s ({:+.4} ms/s), least squares over {} one-second averages",
            frames_to_ms(slope, sample_rate),
            samples.len()
        ),
        format!(
            "  first-second average {first:.1} fr -> last-second average {last:.1} fr; \
             positive = ring filling (capture clock faster than render clock), negative = draining"
        ),
    ];
    if summary.snapshot.underrun_events > 0 || summary.snapshot.overrun_events > 0 {
        lines.push(
            "  warning: under/overruns clip the ring, so the drift above underestimates the real clock difference"
                .to_owned(),
        );
    }
    lines
}

fn latency_lines(summary: &RunSummary<'_>, sample_rate: u32) -> Vec<String> {
    let snapshot = &summary.snapshot;
    let mut lines = Vec::new();
    let render_target = target_padding_frames(
        summary.render.period_frames,
        summary.render_periods,
        summary.render.buffer_frames,
    );
    let exclusive_render = summary.render.exclusive.is_some();
    if exclusive_render {
        lines.push(format!(
            "render stream is EXCLUSIVE: the whole device buffer ({}) is written on every event; \
             --render-periods does not apply",
            format_frames(summary.render.buffer_frames, sample_rate),
        ));
    } else {
        lines.push(format!(
            "render padding target: {} device period(s) x {} fr = {} (device buffer {})",
            summary.render_periods,
            summary.render.period_frames,
            format_frames(render_target, sample_rate),
            format_frames(summary.render.buffer_frames, sample_rate),
        ));
    }
    if let Some(queue) = snapshot.average_render_queue_frames() {
        let label = if exclusive_render {
            "render buffer handed over on each write (avg)"
        } else {
            "render buffer padding after each write (avg)"
        };
        lines.push(format!(
            "{label}: {}",
            format_average_frames(queue, sample_rate)
        ));
    }

    let (Some(fill), Some(queue)) = (
        snapshot.fill_summary(),
        snapshot.average_render_queue_frames(),
    ) else {
        lines.push("estimated end-to-end latency: unavailable (no ring fill samples)".to_owned());
        return lines;
    };
    let estimate = LatencyEstimate::from_frames(
        f64::from(summary.capture.period_frames),
        fill.average_frames,
        queue,
        sample_rate,
    );
    lines.push(format!(
        "estimated end-to-end latency: {} = capture period ({}) + avg ring fill ({}) + avg render {} ({})",
        format_milliseconds(estimate.total_ms()),
        format_milliseconds(estimate.capture_period_ms),
        format_milliseconds(estimate.ring_fill_ms),
        if exclusive_render { "buffer" } else { "padding" },
        format_milliseconds(estimate.render_queue_ms),
    ));
    lines.push(format!("  formula: {}", LatencyEstimate::FORMULA));
    lines.push(
        "  excludes microphone ADC/USB/driver delay and render endpoint/DAC delay".to_owned(),
    );
    if exclusive_render {
        lines.push(
            "  exclusive render: the Windows audio engine adds no delay on this side, but the \
             driver may hold more than the one buffer counted here"
                .to_owned(),
        );
    }
    lines.push(format!(
        "GetStreamLatency (engine-reported, informational): capture {} + render {} = {}",
        format_hns_as_ms(summary.capture.stream_latency_hns),
        format_hns_as_ms(summary.render.stream_latency_hns),
        format_hns_as_ms(summary.capture.stream_latency_hns + summary.render.stream_latency_hns),
    ));
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::exclusive::{ExclusiveSampleFormat, probe_candidates};
    use crate::flow::Flow;
    use crate::format::StreamFormat;
    use crate::stats::SharedStats;
    use crate::stream::PeriodSource;

    const SAMPLE_RATE: u32 = 48_000;
    const HNS_PER_10_MS: i64 = 100_000;

    fn report(flow: Flow) -> StreamReport {
        StreamReport {
            flow,
            device_name: "Test device".to_owned(),
            format: StreamFormat::f32(SAMPLE_RATE, 1, 4),
            needs_conversion: false,
            low_latency: false,
            buffer_frames: 960,
            period_frames: 480,
            period_source: PeriodSource::EngineCurrent,
            stream_latency_hns: HNS_PER_10_MS,
            mmcss_registered: true,
            exclusive: None,
        }
    }

    #[test]
    fn formats_frames_with_milliseconds() {
        assert_eq!(format_frames(480, SAMPLE_RATE), "480 fr (10.000 ms)");
        assert_eq!(
            format_average_frames(240.0, SAMPLE_RATE),
            "240.0 fr (5.000 ms)"
        );
    }

    #[test]
    fn verdict_depends_on_minimum_period() {
        assert!(sub_10ms_verdict(128, SAMPLE_RATE).starts_with("YES"));
        assert!(sub_10ms_verdict(480, SAMPLE_RATE).starts_with("NO"));
    }

    #[test]
    fn stream_report_mentions_key_figures() {
        let text = format_stream_report(&report(Flow::Capture));
        assert!(text.contains("capture stream: Test device"));
        assert!(text.contains("480 fr (10.000 ms)"));
        assert!(text.contains("GetStreamLatency:   10.000 ms"));
    }

    #[test]
    fn summary_states_formula_and_estimate() {
        let stats = SharedStats::default();
        stats.record_fill(480);
        stats.record_fill(480);
        stats.record_render_queue(480);
        let capture = report(Flow::Capture);
        let render = report(Flow::Render);
        let per_second = [480.0, 482.0, 484.0];
        let summary = RunSummary {
            capture: &capture,
            render: &render,
            snapshot: stats.snapshot(),
            per_second_fill: &per_second,
            elapsed_seconds: 3.0,
            render_periods: 1,
        };
        let text = format_run_summary(&summary);
        assert!(text.contains("estimated end-to-end latency: 30.000 ms"));
        assert!(text.contains("formula: capture period + average ring fill"));
        assert!(text.contains("render padding target: 1 device period(s) x 480 fr = 480 fr"));
        assert!(text.contains("ring-fill drift: +2.00 frames/s"));
    }

    #[test]
    fn summary_without_samples_explains_why() {
        let stats = SharedStats::default();
        let capture = report(Flow::Capture);
        let render = report(Flow::Render);
        let summary = RunSummary {
            capture: &capture,
            render: &render,
            snapshot: stats.snapshot(),
            per_second_fill: &[],
            elapsed_seconds: 1.0,
            render_periods: 2,
        };
        let text = format_run_summary(&summary);
        assert!(text.contains("never sampled"));
        assert!(text.contains("render padding target: 2 device period(s) x 480 fr = 960 fr"));
        assert!(text.contains("unavailable"));
        assert!(text.contains("not enough full seconds"));
    }

    fn exclusive_render_report() -> StreamReport {
        let probes =
            probe_candidates::<()>(|format| Ok(format == ExclusiveSampleFormat::Pcm24In32))
                .unwrap();
        StreamReport {
            exclusive: Some(ExclusiveReport {
                sample_format: ExclusiveSampleFormat::Pcm24In32,
                probes,
                device_default_period_hns: 100_000,
                device_minimum_period_hns: 30_000,
                requested_duration_hns: 30_000,
                realigned: true,
            }),
            buffer_frames: 144,
            period_frames: 144,
            period_source: PeriodSource::ExclusiveBuffer,
            ..report(Flow::Render)
        }
    }

    #[test]
    fn exclusive_stream_report_states_mode_format_and_buffer() {
        let text = format_stream_report(&exclusive_render_report());
        assert!(text.contains("mode:               EXCLUSIVE, event-driven"));
        assert!(text.contains("48000 Hz, 1 ch, 24-bit PCM in 32-bit container (device format"));
        assert!(text.contains("engine conversion:  none (exclusive mode"));
        assert!(text.contains("32-bit float") && text.contains("rejected"));
        assert!(text.contains("device period:      default 10.000 ms | minimum 3.000 ms"));
        assert!(text.contains("requested buffer:   3.000 ms (re-aligned"));
        assert!(text.contains("buffer size:        144 fr (3.000 ms)"));
        assert!(text.contains("exclusive event mode: period = buffer"));
    }

    #[test]
    fn shared_stream_report_has_no_exclusive_lines() {
        let text = format_stream_report(&report(Flow::Render));
        assert!(text.contains("shared, event-driven, regular Initialize"));
        assert!(!text.contains("EXCLUSIVE"));
        assert!(!text.contains("exclusive format probe"));
    }

    #[test]
    fn exclusive_summary_adapts_the_latency_text() {
        let stats = SharedStats::default();
        stats.record_fill(480);
        stats.record_render_queue(144);
        let capture = report(Flow::Capture);
        let render = exclusive_render_report();
        let per_second = [480.0, 480.0, 480.0];
        let summary = RunSummary {
            capture: &capture,
            render: &render,
            snapshot: stats.snapshot(),
            per_second_fill: &per_second,
            elapsed_seconds: 3.0,
            render_periods: 1,
        };
        let text = format_run_summary(&summary);
        assert!(text.contains("render stream is EXCLUSIVE: the whole device buffer (144 fr"));
        assert!(!text.contains("render padding target"));
        assert!(text.contains("avg render buffer (3.000 ms)"));
        assert!(text.contains("exclusive render: the Windows audio engine adds no delay"));
    }

    #[test]
    fn tick_line_reports_priming_before_data() {
        let stats = SharedStats::default();
        let snapshot = stats.snapshot();
        let line = format_tick_line(1, &snapshot, &snapshot, SAMPLE_RATE);
        assert!(line.contains("priming"));
    }
}

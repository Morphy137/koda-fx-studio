//! Latency estimate of the two output paths (pure arithmetic).

use crate::drift::shared_target_padding_frames;
use crate::status::{PathStatus, StreamInfo, StreamMode};

const MS_PER_SECOND: f64 = 1_000.0;

/// Frames queued in the device on average once the render loop is in steady state.
///
/// Exclusive streams hand the whole device buffer over on each event, so audio waits about one
/// buffer; shared streams keep one period queued.
pub fn render_queue_frames(stream: &StreamInfo) -> u32 {
    match stream.mode {
        StreamMode::Exclusive => stream.buffer_frames,
        StreamMode::Shared | StreamMode::SharedFallback => {
            shared_target_padding_frames(stream.period_frames, stream.buffer_frames)
        }
    }
}

fn frames_to_ms(frames: f64, sample_rate: u32) -> f64 {
    frames / f64::from(sample_rate) * MS_PER_SECOND
}

/// Delay from capture to one output, in milliseconds:
/// capture period + smoothed ring fill + processor latency + frames queued in the output device.
///
/// Returns `None` while the path is not primed, because its fill is not meaningful yet.
pub fn path_latency_ms(
    capture: &StreamInfo,
    processor_latency_frames: u32,
    output: &StreamInfo,
    path: &PathStatus,
) -> Option<f64> {
    if !path.primed {
        return None;
    }
    let frames = f64::from(capture.period_frames)
        + f64::from(path.ring_fill_frames)
        + f64::from(processor_latency_frames)
        + f64::from(render_queue_frames(output));
    Some(frames_to_ms(frames, capture.sample_rate))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::status::{SampleFormat, StreamRole};

    fn stream(role: StreamRole, mode: StreamMode, period: u32, buffer: u32) -> StreamInfo {
        StreamInfo {
            role,
            device_id: String::new(),
            device_name: String::new(),
            mode,
            sample_rate: 48_000,
            channels: 2,
            sample_format: SampleFormat::Float32,
            period_frames: period,
            buffer_frames: buffer,
        }
    }

    fn primed(fill: f32) -> PathStatus {
        PathStatus {
            primed: true,
            ring_fill_frames: fill,
            resample_ratio: 1.0,
            ..PathStatus::default()
        }
    }

    #[test]
    fn exclusive_queue_is_the_whole_buffer() {
        let cable = stream(StreamRole::Cable, StreamMode::Exclusive, 96, 96);
        assert_eq!(render_queue_frames(&cable), 96);
    }

    #[test]
    fn shared_queue_is_one_period() {
        let monitor = stream(StreamRole::Monitor, StreamMode::Shared, 480, 1_056);
        assert_eq!(render_queue_frames(&monitor), 480);
        let fallback = stream(StreamRole::Cable, StreamMode::SharedFallback, 480, 1_056);
        assert_eq!(render_queue_frames(&fallback), 480);
    }

    #[test]
    fn cable_path_adds_up_every_stage() {
        let capture = stream(StreamRole::Capture, StreamMode::Shared, 480, 960);
        let cable = stream(StreamRole::Cable, StreamMode::Exclusive, 96, 96);
        // 480 + 576 + 0 + 96 frames = 1152 frames = 24 ms.
        let latency = path_latency_ms(&capture, 0, &cable, &primed(576.0)).unwrap();
        assert!((latency - 24.0).abs() < 1e-9);
    }

    #[test]
    fn processor_latency_is_included() {
        let capture = stream(StreamRole::Capture, StreamMode::Shared, 480, 960);
        let cable = stream(StreamRole::Cable, StreamMode::Exclusive, 96, 96);
        let with_processor = path_latency_ms(&capture, 480, &cable, &primed(576.0)).unwrap();
        assert!((with_processor - 34.0).abs() < 1e-9);
    }

    #[test]
    fn an_unprimed_path_has_no_estimate() {
        let capture = stream(StreamRole::Capture, StreamMode::Shared, 480, 960);
        let cable = stream(StreamRole::Cable, StreamMode::Exclusive, 96, 96);
        assert!(path_latency_ms(&capture, 0, &cable, &PathStatus::default()).is_none());
    }
}

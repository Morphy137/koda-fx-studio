//! Plain data describing the running engine; everything here is `Serialize` for the UI.

use std::fmt;

use serde::Serialize;

/// The three audio streams the engine runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StreamRole {
    Capture,
    Cable,
    Monitor,
}

impl StreamRole {
    pub const ALL: [StreamRole; 3] = [StreamRole::Capture, StreamRole::Cable, StreamRole::Monitor];

    pub fn label(self) -> &'static str {
        match self {
            StreamRole::Capture => "capture",
            StreamRole::Cable => "cable",
            StreamRole::Monitor => "monitor",
        }
    }

    /// Stable numeric code used to publish the role through atomics.
    pub(crate) fn code(self) -> u8 {
        match self {
            StreamRole::Capture => 1,
            StreamRole::Cable => 2,
            StreamRole::Monitor => 3,
        }
    }

    pub(crate) fn from_code(code: u8) -> Option<Self> {
        Self::ALL.into_iter().find(|role| role.code() == code)
    }
}

impl fmt::Display for StreamRole {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.label())
    }
}

/// How a stream was opened.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StreamMode {
    Exclusive,
    Shared,
    /// Exclusive mode was wanted but unavailable, so the stream runs in shared mode.
    SharedFallback,
}

/// Sample layout of the data exchanged with the device.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SampleFormat {
    Float32,
    Pcm24Packed,
    Pcm16,
}

impl SampleFormat {
    pub fn bytes_per_sample(self) -> usize {
        match self {
            SampleFormat::Float32 => 4,
            SampleFormat::Pcm24Packed => 3,
            SampleFormat::Pcm16 => 2,
        }
    }
}

/// Negotiated parameters of one opened stream.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StreamInfo {
    pub role: StreamRole,
    pub device_id: String,
    pub device_name: String,
    pub mode: StreamMode,
    pub sample_rate: u32,
    pub channels: u16,
    pub sample_format: SampleFormat,
    pub period_frames: u32,
    pub buffer_frames: u32,
}

/// Peak and RMS of a block of audio, linear (1.0 = full scale).
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct LevelReading {
    pub peak: f32,
    pub rms: f32,
}

/// Health of one output path (ring plus resampler plus device).
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct PathStatus {
    /// True once the ring was filled to its target and playback started.
    pub primed: bool,
    /// Smoothed ring fill, in frames.
    pub ring_fill_frames: f32,
    /// Input frames consumed per output frame (1.0 = clocks match).
    pub resample_ratio: f64,
    /// Number of times the device asked for more audio than the ring held.
    pub underruns: u64,
    /// Frames replaced by silence because of underruns.
    pub underrun_frames: u64,
    /// Frames dropped because the ring was full or had to be resynchronised.
    pub overrun_frames: u64,
}

/// Estimated delay from the microphone's WASAPI packet to each output, in milliseconds.
///
/// Excludes the microphone's own ADC/USB delay and anything after the device (for the cable,
/// the cable's internal buffer and the receiving application).
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct LatencyEstimate {
    pub cable_ms: Option<f64>,
    pub monitor_ms: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EngineState {
    Starting,
    Running,
    /// A stream failed; every stream was stopped.
    Failed,
    Stopped,
}

impl EngineState {
    pub(crate) fn code(self) -> u8 {
        match self {
            EngineState::Starting => 0,
            EngineState::Running => 1,
            EngineState::Failed => 2,
            EngineState::Stopped => 3,
        }
    }

    pub(crate) fn from_code(code: u8) -> Self {
        match code {
            1 => EngineState::Running,
            2 => EngineState::Failed,
            3 => EngineState::Stopped,
            _ => EngineState::Starting,
        }
    }
}

/// The error that put the engine into [`EngineState::Failed`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StreamFailure {
    pub stream: StreamRole,
    pub hresult: u32,
    pub description: String,
}

/// Cheap snapshot of the engine, built from atomics.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct EngineStatus {
    pub state: EngineState,
    pub failure: Option<StreamFailure>,
    pub capture: Option<StreamInfo>,
    pub cable: Option<StreamInfo>,
    /// Last opened monitor stream; the stream only exists while monitoring is on.
    pub monitor: Option<StreamInfo>,
    pub monitor_available: bool,
    pub monitor_enabled: bool,
    pub monitor_stream_open: bool,
    pub monitor_gain_db: f32,
    /// Levels since the previous call to `status()`.
    pub input: LevelReading,
    pub output: LevelReading,
    pub hardware_muted: bool,
    pub cable_path: PathStatus,
    pub monitor_path: PathStatus,
    pub captured_frames: u64,
    pub capture_discontinuities: u64,
    pub processor_latency_frames: u32,
    pub latency: LatencyEstimate,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn role_codes_round_trip() {
        for role in StreamRole::ALL {
            assert_eq!(StreamRole::from_code(role.code()), Some(role));
        }
        assert_eq!(StreamRole::from_code(0), None);
    }

    #[test]
    fn state_codes_round_trip() {
        for state in [
            EngineState::Starting,
            EngineState::Running,
            EngineState::Failed,
            EngineState::Stopped,
        ] {
            assert_eq!(EngineState::from_code(state.code()), state);
        }
    }

    #[test]
    fn sample_sizes() {
        assert_eq!(SampleFormat::Float32.bytes_per_sample(), 4);
        assert_eq!(SampleFormat::Pcm24Packed.bytes_per_sample(), 3);
        assert_eq!(SampleFormat::Pcm16.bytes_per_sample(), 2);
    }
}

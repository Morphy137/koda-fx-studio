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
    /// Unrecoverable: the audio processor was lost, so no session can ever start again.
    Failed,
    Stopped,
    /// A device is missing or a stream failed; the supervisor keeps trying to start a new
    /// session. See [`EngineStatus::reconnect_reason`].
    Reconnecting,
}

impl EngineState {
    pub(crate) fn code(self) -> u8 {
        match self {
            EngineState::Starting => 0,
            EngineState::Running => 1,
            EngineState::Failed => 2,
            EngineState::Stopped => 3,
            EngineState::Reconnecting => 4,
        }
    }

    pub(crate) fn from_code(code: u8) -> Self {
        match code {
            1 => EngineState::Running,
            2 => EngineState::Failed,
            3 => EngineState::Stopped,
            4 => EngineState::Reconnecting,
            _ => EngineState::Starting,
        }
    }
}

/// Why the engine is looking for a new session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ReconnectReason {
    /// The microphone or the virtual cable is not present (yet).
    DeviceMissing { detail: String },
    /// A device was removed, disabled or taken over (`AUDCLNT_E_DEVICE_INVALIDATED`).
    DeviceLost { stream: StreamRole, hresult: u32 },
    /// A stream failed for another reason.
    StreamFailed {
        stream: StreamRole,
        hresult: u32,
        description: String,
    },
    /// The devices are present but a stream could not be opened.
    OpenFailed {
        hresult: Option<u32>,
        description: String,
    },
    /// A better device is now available (for example the default microphone was plugged back in), so the
    /// session restarts on it.
    DevicesChanged,
}

impl fmt::Display for ReconnectReason {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DeviceMissing { detail } => write!(formatter, "device missing: {detail}"),
            Self::DeviceLost { stream, hresult } => {
                write!(formatter, "{stream} device lost (HRESULT 0x{hresult:08X})")
            }
            Self::StreamFailed {
                stream,
                description,
                ..
            } => write!(formatter, "{stream} stream failed: {description}"),
            Self::OpenFailed { description, .. } => {
                write!(formatter, "cannot open the streams: {description}")
            }
            Self::DevicesChanged => formatter.write_str("devices changed"),
        }
    }
}

/// Why the monitoring path cannot play right now. The voice path is not affected.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MonitorUnavailableReason {
    /// There is no render device to monitor on.
    NoDevice,
    /// The only candidate is the virtual cable itself, which is never a monitor.
    IsCable,
    /// The monitor device failed (unplugged, invalidated, could not be opened).
    DeviceFailed {
        hresult: Option<u32>,
        description: String,
    },
}

/// Health of the monitoring path, independent of the voice path.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MonitorAvailability {
    /// A monitor device is resolved and its path is running (the stream itself only opens while
    /// monitoring is switched on).
    Available,
    /// The monitor path failed and is being restarted with backoff.
    Recovering,
    /// No monitor device is available (or the voice path is down); resumes on its own.
    #[default]
    Unavailable,
}

/// The unrecoverable error that put the engine into [`EngineState::Failed`].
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
    /// Why the engine is in [`EngineState::Reconnecting`]; `None` otherwise.
    pub reconnect_reason: Option<ReconnectReason>,
    /// Number of times a session was successfully restarted after a loss or device change.
    pub reconnections: u64,
    /// Health of the monitor path. `monitor_available` is true unless this is `Unavailable`.
    pub monitor_availability: MonitorAvailability,
    pub feedback: FeedbackStatus,
}

/// Live acoustic-feedback warning (see `feedback`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct FeedbackStatus {
    /// A feedback build-up was detected and not acknowledged yet.
    pub detected: bool,
    /// The monitored voice is currently cut because of it.
    pub ducked: bool,
    /// Whether detection cuts the monitor by itself.
    pub auto_duck: bool,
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
            EngineState::Reconnecting,
        ] {
            assert_eq!(EngineState::from_code(state.code()), state);
        }
    }

    #[test]
    fn reconnect_reasons_are_readable() {
        let lost = ReconnectReason::DeviceLost {
            stream: StreamRole::Capture,
            hresult: 0x8889_0004,
        };
        assert!(lost.to_string().contains("capture"));
        assert!(lost.to_string().contains("0x88890004"));
        assert!(
            ReconnectReason::DeviceMissing {
                detail: "no capture device".to_owned()
            }
            .to_string()
            .contains("no capture device")
        );
    }

    #[test]
    fn sample_sizes() {
        assert_eq!(SampleFormat::Float32.bytes_per_sample(), 4);
        assert_eq!(SampleFormat::Pcm24Packed.bytes_per_sample(), 3);
        assert_eq!(SampleFormat::Pcm16.bytes_per_sample(), 2);
    }
}

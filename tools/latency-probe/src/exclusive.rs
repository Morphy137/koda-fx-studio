//! Pure logic of the opt-in exclusive-mode render stream: the CABLE-only safety guard, the
//! candidate sample formats, the f32 to PCM conversion and the buffer alignment arithmetic.
//!
//! Exclusive mode takes a device away from the Windows audio engine, so it is only ever allowed
//! on a virtual cable render endpoint. The guard is a type: every wasapi wrapper that touches an
//! exclusive stream demands an [`ExclusiveRenderPermit`], and the only way to obtain one is
//! [`ExclusiveRenderPermit::for_endpoint`], which refuses capture endpoints and any render
//! endpoint whose name does not contain "CABLE". There is deliberately no override.

use windows::Win32::Media::Audio::WAVEFORMATEXTENSIBLE;

use crate::error::{ProbeError, Result};
use crate::flow::Flow;
use crate::format::{ExtensibleLayout, SampleKind, default_channel_mask, extensible_waveformat};
use crate::units::frames_to_hns;
use crate::wasapi::Endpoint;

/// Substring (case-insensitive) every virtual-cable endpoint name must contain.
pub const CABLE_NAME_MARKER: &str = "cable";

/// Sample rate and channel count of the `exclusive-formats` listing.
pub const LISTING_SAMPLE_RATE: u32 = 48_000;
pub const LISTING_CHANNELS: u16 = 2;

const BITS_PER_BYTE: u16 = 8;
const BITS_32: u16 = 32;
const BITS_24: u16 = 24;
const BITS_16: u16 = 16;
const BYTES_PER_24_BIT_SAMPLE: usize = 3;
/// Left shift that moves a 24-bit sample into the most significant bits of a 32-bit container.
const SHIFT_24_INTO_32: u32 = 8;
const I16_FULL_SCALE: f32 = 32_767.0;
const I24_FULL_SCALE: f32 = 8_388_607.0;

pub fn is_cable_name(name: &str) -> bool {
    name.to_lowercase().contains(CABLE_NAME_MARKER)
}

/// Proof that exclusive mode was authorised for one specific virtual-cable render endpoint.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExclusiveRenderPermit {
    endpoint_id: String,
}

impl ExclusiveRenderPermit {
    /// Grants exclusive mode for `endpoint`, or explains why it is refused. Called before any
    /// stream is opened.
    pub fn for_endpoint(endpoint: &Endpoint) -> Result<Self> {
        if endpoint.flow != Flow::Render {
            return Err(ProbeError::new(format!(
                "exclusive mode is only allowed on a render device; \"{}\" is a {} device",
                endpoint.name,
                endpoint.flow.label()
            )));
        }
        if !is_cable_name(&endpoint.name) {
            return Err(ProbeError::new(format!(
                "refusing exclusive mode on \"{}\": exclusive mode is only allowed on a virtual \
                 cable render device (its name must contain \"CABLE\"), and there is no override",
                endpoint.name
            )));
        }
        Ok(Self {
            endpoint_id: endpoint.id.clone(),
        })
    }

    pub fn authorises(&self, endpoint: &Endpoint) -> bool {
        endpoint.flow == Flow::Render && endpoint.id == self.endpoint_id
    }
}

/// Sample layouts tried, in order of preference, when opening the render stream exclusively.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExclusiveSampleFormat {
    Float32,
    Pcm24In32,
    Pcm24Packed,
    Pcm16,
}

/// Candidate formats in the order they are preferred.
pub const CANDIDATE_FORMATS: [ExclusiveSampleFormat; 4] = [
    ExclusiveSampleFormat::Float32,
    ExclusiveSampleFormat::Pcm24In32,
    ExclusiveSampleFormat::Pcm24Packed,
    ExclusiveSampleFormat::Pcm16,
];

impl ExclusiveSampleFormat {
    fn container_bits(self) -> u16 {
        match self {
            ExclusiveSampleFormat::Float32 | ExclusiveSampleFormat::Pcm24In32 => BITS_32,
            ExclusiveSampleFormat::Pcm24Packed => BITS_24,
            ExclusiveSampleFormat::Pcm16 => BITS_16,
        }
    }

    fn valid_bits(self) -> u16 {
        match self {
            ExclusiveSampleFormat::Float32 => BITS_32,
            ExclusiveSampleFormat::Pcm24In32 | ExclusiveSampleFormat::Pcm24Packed => BITS_24,
            ExclusiveSampleFormat::Pcm16 => BITS_16,
        }
    }

    fn kind(self) -> SampleKind {
        match self {
            ExclusiveSampleFormat::Float32 => SampleKind::Float,
            _ => SampleKind::Pcm,
        }
    }

    pub fn bytes_per_sample(self) -> usize {
        usize::from(self.container_bits() / BITS_PER_BYTE)
    }

    pub fn bytes_per_frame(self, channels: u16) -> usize {
        self.bytes_per_sample() * usize::from(channels)
    }

    pub fn label(self) -> &'static str {
        match self {
            ExclusiveSampleFormat::Float32 => "32-bit float",
            ExclusiveSampleFormat::Pcm24In32 => "24-bit PCM in 32-bit container",
            ExclusiveSampleFormat::Pcm24Packed => "24-bit PCM packed (3 bytes per sample)",
            ExclusiveSampleFormat::Pcm16 => "16-bit PCM",
        }
    }

    /// "48000 Hz, 2 ch, 24-bit PCM in 32-bit container".
    pub fn describe(self, sample_rate: u32, channels: u16) -> String {
        format!("{sample_rate} Hz, {channels} ch, {}", self.label())
    }

    /// The WAVEFORMATEXTENSIBLE offered to `IsFormatSupported` and `Initialize`.
    pub fn waveformat(self, sample_rate: u32, channels: u16) -> WAVEFORMATEXTENSIBLE {
        extensible_waveformat(&ExtensibleLayout {
            sample_rate,
            channels,
            channel_mask: default_channel_mask(channels),
            container_bits: self.container_bits(),
            valid_bits: self.valid_bits(),
            kind: self.kind(),
        })
    }
}

/// Verdict of `IsFormatSupported(EXCLUSIVE)` for one candidate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FormatSupport {
    pub format: ExclusiveSampleFormat,
    pub accepted: bool,
}

/// Runs `is_accepted` on every candidate (in preference order) and keeps every verdict.
pub fn probe_candidates<E>(
    mut is_accepted: impl FnMut(ExclusiveSampleFormat) -> std::result::Result<bool, E>,
) -> std::result::Result<Vec<FormatSupport>, E> {
    CANDIDATE_FORMATS
        .iter()
        .map(|&format| is_accepted(format).map(|accepted| FormatSupport { format, accepted }))
        .collect()
}

/// The preferred format among the accepted ones.
pub fn first_accepted(probes: &[FormatSupport]) -> Option<ExclusiveSampleFormat> {
    probes
        .iter()
        .find(|probe| probe.accepted)
        .map(|probe| probe.format)
}

/// How an exclusive render stream was opened, for the stream report.
#[derive(Debug, Clone)]
pub struct ExclusiveReport {
    pub sample_format: ExclusiveSampleFormat,
    pub probes: Vec<FormatSupport>,
    pub device_default_period_hns: i64,
    pub device_minimum_period_hns: i64,
    /// Buffer duration passed to the `Initialize` call that succeeded.
    pub requested_duration_hns: i64,
    /// True when the first `Initialize` reported `AUDCLNT_E_BUFFER_SIZE_NOT_ALIGNED` and the
    /// stream was opened with the aligned duration instead.
    pub realigned: bool,
}

/// One line per candidate: "  32-bit float ... accepted".
pub fn format_probe_lines(
    probes: &[FormatSupport],
    sample_rate: u32,
    channels: u16,
) -> Vec<String> {
    probes
        .iter()
        .map(|probe| {
            let verdict = if probe.accepted {
                "accepted"
            } else {
                "rejected"
            };
            format!(
                "  {:<52} {verdict}",
                probe.format.describe(sample_rate, channels)
            )
        })
        .collect()
}

/// Buffer duration (100-ns units) that corresponds to exactly `buffer_frames`, used to retry
/// `Initialize` after `AUDCLNT_E_BUFFER_SIZE_NOT_ALIGNED` reported the aligned size.
pub fn aligned_buffer_duration_hns(buffer_frames: u32, sample_rate: u32) -> i64 {
    i64::try_from(frames_to_hns(u64::from(buffer_frames), sample_rate)).unwrap_or(i64::MAX)
}

/// Replaces NaN by silence and limits the sample to the legal range.
fn sanitise(sample: f32) -> f32 {
    if sample.is_nan() {
        0.0
    } else {
        sample.clamp(-1.0, 1.0)
    }
}

pub fn f32_to_i16(sample: f32) -> i16 {
    (sanitise(sample) * I16_FULL_SCALE).round() as i16
}

/// 24-bit signed value held in an `i32` (range -8388607 to 8388607).
pub fn f32_to_i24(sample: f32) -> i32 {
    (sanitise(sample) * I24_FULL_SCALE).round() as i32
}

/// Converts interleaved f32 samples into the exclusive stream's byte layout (little endian).
///
/// Real-time safe: no allocation, no panics. Only as many samples as fit in `destination` are
/// written; `destination` is expected to hold `samples.len() * bytes_per_sample` bytes.
pub fn write_samples(format: ExclusiveSampleFormat, samples: &[f32], destination: &mut [u8]) {
    let slots = destination.chunks_exact_mut(format.bytes_per_sample());
    for (&sample, slot) in samples.iter().zip(slots) {
        match format {
            ExclusiveSampleFormat::Float32 => {
                slot.copy_from_slice(&sanitise(sample).to_le_bytes());
            }
            ExclusiveSampleFormat::Pcm24In32 => {
                slot.copy_from_slice(&(f32_to_i24(sample) << SHIFT_24_INTO_32).to_le_bytes());
            }
            ExclusiveSampleFormat::Pcm24Packed => {
                let bytes = f32_to_i24(sample).to_le_bytes();
                slot.copy_from_slice(&bytes[..BYTES_PER_24_BIT_SAMPLE]);
            }
            ExclusiveSampleFormat::Pcm16 => {
                slot.copy_from_slice(&f32_to_i16(sample).to_le_bytes());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_RATE: u32 = 48_000;

    fn endpoint(flow: Flow, name: &str) -> Endpoint {
        Endpoint {
            flow,
            id: format!("{{id-of-{name}}}"),
            name: name.to_owned(),
        }
    }

    #[test]
    fn cable_render_endpoints_get_a_permit_in_any_case() {
        for name in ["CABLE Input (VB-Audio Virtual Cable)", "cable in 16ch"] {
            assert!(ExclusiveRenderPermit::for_endpoint(&endpoint(Flow::Render, name)).is_ok());
        }
    }

    #[test]
    fn non_cable_render_endpoints_are_refused() {
        for name in ["Headphones (Realtek Audio)", "Speakers", "Fifine K688"] {
            let error = ExclusiveRenderPermit::for_endpoint(&endpoint(Flow::Render, name))
                .unwrap_err()
                .to_string();
            assert!(error.contains(name));
            assert!(error.contains("no override"));
        }
    }

    #[test]
    fn capture_endpoints_are_refused_even_when_named_cable() {
        let error = ExclusiveRenderPermit::for_endpoint(&endpoint(
            Flow::Capture,
            "CABLE Output (VB-Audio Virtual Cable)",
        ))
        .unwrap_err()
        .to_string();
        assert!(error.contains("render device"));
    }

    #[test]
    fn a_permit_covers_only_its_own_endpoint() {
        let cable = endpoint(Flow::Render, "CABLE Input");
        let other_cable = endpoint(Flow::Render, "CABLE In 16ch");
        let microphone = endpoint(Flow::Capture, "CABLE Input");
        let permit = ExclusiveRenderPermit::for_endpoint(&cable).unwrap();
        assert!(permit.authorises(&cable));
        assert!(!permit.authorises(&other_cable));
        assert!(!permit.authorises(&microphone));
    }

    #[test]
    fn candidates_are_float_then_24_bit_then_16_bit() {
        assert_eq!(
            CANDIDATE_FORMATS,
            [
                ExclusiveSampleFormat::Float32,
                ExclusiveSampleFormat::Pcm24In32,
                ExclusiveSampleFormat::Pcm24Packed,
                ExclusiveSampleFormat::Pcm16,
            ]
        );
    }

    #[test]
    fn candidate_waveformats_describe_their_layout() {
        let cases = [
            (ExclusiveSampleFormat::Float32, 32, 32, 8, 3u128),
            (ExclusiveSampleFormat::Pcm24In32, 32, 24, 8, 1),
            (ExclusiveSampleFormat::Pcm24Packed, 24, 24, 6, 1),
            (ExclusiveSampleFormat::Pcm16, 16, 16, 4, 1),
        ];
        for (format, container, valid, block_align, subtype_low) in cases {
            let wave = format.waveformat(SAMPLE_RATE, 2);
            let (rate, channels, bits, align, bytes_per_second, valid_bits, mask, sub) = (
                wave.Format.nSamplesPerSec,
                wave.Format.nChannels,
                wave.Format.wBitsPerSample,
                wave.Format.nBlockAlign,
                wave.Format.nAvgBytesPerSec,
                // SAFETY: the union is always initialised through `wValidBitsPerSample`.
                unsafe { wave.Samples.wValidBitsPerSample },
                wave.dwChannelMask,
                wave.SubFormat,
            );
            assert_eq!(rate, SAMPLE_RATE);
            assert_eq!(channels, 2);
            assert_eq!(bits, container);
            assert_eq!(valid_bits, valid);
            assert_eq!(align, block_align);
            assert_eq!(bytes_per_second, SAMPLE_RATE * u32::from(block_align));
            assert_eq!(mask, 0x3);
            assert_eq!(sub.to_u128() >> 96, subtype_low);
            assert_eq!(format.bytes_per_frame(2), usize::from(block_align));
        }
    }

    #[test]
    fn first_accepted_follows_preference_order() {
        let probes = probe_candidates::<()>(|format| {
            Ok(matches!(
                format,
                ExclusiveSampleFormat::Pcm24Packed | ExclusiveSampleFormat::Pcm16
            ))
        })
        .unwrap();
        assert_eq!(probes.len(), CANDIDATE_FORMATS.len());
        assert_eq!(
            first_accepted(&probes),
            Some(ExclusiveSampleFormat::Pcm24Packed)
        );
    }

    #[test]
    fn no_accepted_format_gives_none() {
        let probes = probe_candidates::<()>(|_| Ok(false)).unwrap();
        assert_eq!(first_accepted(&probes), None);
    }

    #[test]
    fn a_probe_error_aborts_the_probing() {
        let result = probe_candidates(|format| {
            if format == ExclusiveSampleFormat::Pcm24In32 {
                Err("boom")
            } else {
                Ok(false)
            }
        });
        assert_eq!(result, Err("boom"));
    }

    #[test]
    fn probe_lines_list_every_candidate_with_its_verdict() {
        let probes =
            probe_candidates::<()>(|format| Ok(format == ExclusiveSampleFormat::Pcm16)).unwrap();
        let lines = format_probe_lines(&probes, SAMPLE_RATE, 2);
        assert_eq!(lines.len(), 4);
        assert!(lines[0].contains("32-bit float") && lines[0].ends_with("rejected"));
        assert!(lines[3].contains("16-bit PCM") && lines[3].ends_with("accepted"));
    }

    #[test]
    fn aligned_duration_round_trips_to_the_same_frames() {
        assert_eq!(aligned_buffer_duration_hns(480, SAMPLE_RATE), 100_000);
        assert_eq!(aligned_buffer_duration_hns(144, SAMPLE_RATE), 30_000);
        for frames in [96_u32, 144, 192, 480, 1_056] {
            let hns = aligned_buffer_duration_hns(frames, SAMPLE_RATE);
            let back = (hns as f64 * f64::from(SAMPLE_RATE) / 10_000_000.0).round() as u32;
            assert_eq!(back, frames);
        }
    }

    #[test]
    fn aligned_duration_of_a_zero_rate_is_zero() {
        assert_eq!(aligned_buffer_duration_hns(480, 0), 0);
    }

    #[test]
    fn i16_conversion_scales_and_clamps() {
        assert_eq!(f32_to_i16(0.0), 0);
        assert_eq!(f32_to_i16(1.0), 32_767);
        assert_eq!(f32_to_i16(-1.0), -32_767);
        assert_eq!(f32_to_i16(0.5), 16_384);
        assert_eq!(f32_to_i16(3.0), 32_767);
        assert_eq!(f32_to_i16(-3.0), -32_767);
        assert_eq!(f32_to_i16(f32::NAN), 0);
        assert_eq!(f32_to_i16(f32::INFINITY), 32_767);
    }

    #[test]
    fn i24_conversion_scales_and_clamps() {
        assert_eq!(f32_to_i24(0.0), 0);
        assert_eq!(f32_to_i24(1.0), 8_388_607);
        assert_eq!(f32_to_i24(-1.0), -8_388_607);
        assert_eq!(f32_to_i24(2.0), 8_388_607);
        assert_eq!(f32_to_i24(-2.0), -8_388_607);
        assert_eq!(f32_to_i24(f32::NAN), 0);
    }

    #[test]
    fn float_samples_are_copied_and_clamped() {
        let mut bytes = [0u8; 12];
        write_samples(
            ExclusiveSampleFormat::Float32,
            &[0.25, 2.0, f32::NAN],
            &mut bytes,
        );
        assert_eq!(bytes[0..4], 0.25f32.to_le_bytes());
        assert_eq!(bytes[4..8], 1.0f32.to_le_bytes());
        assert_eq!(bytes[8..12], 0.0f32.to_le_bytes());
    }

    #[test]
    fn pcm16_samples_are_little_endian() {
        let mut bytes = [0u8; 6];
        write_samples(ExclusiveSampleFormat::Pcm16, &[1.0, -1.0, 0.0], &mut bytes);
        assert_eq!(bytes[0..2], 32_767i16.to_le_bytes());
        assert_eq!(bytes[2..4], (-32_767i16).to_le_bytes());
        assert_eq!(bytes[4..6], [0, 0]);
    }

    #[test]
    fn pcm24_in_32_is_left_justified() {
        let mut bytes = [0u8; 8];
        write_samples(ExclusiveSampleFormat::Pcm24In32, &[1.0, -1.0], &mut bytes);
        assert_eq!(bytes[0..4], (8_388_607i32 << 8).to_le_bytes());
        assert_eq!(bytes[4..8], (-8_388_607i32 << 8).to_le_bytes());
    }

    #[test]
    fn pcm24_packed_uses_three_bytes_per_sample() {
        let mut bytes = [0xAAu8; 9];
        write_samples(
            ExclusiveSampleFormat::Pcm24Packed,
            &[1.0, -1.0, 0.0],
            &mut bytes,
        );
        assert_eq!(bytes[0..3], [0xFF, 0xFF, 0x7F]);
        assert_eq!(bytes[3..6], [0x01, 0x00, 0x80]);
        assert_eq!(bytes[6..9], [0, 0, 0]);
    }

    #[test]
    fn conversion_never_writes_past_the_destination() {
        let mut bytes = [0u8; 3];
        write_samples(ExclusiveSampleFormat::Pcm16, &[1.0, 1.0, 1.0], &mut bytes);
        assert_eq!(bytes[0..2], 32_767i16.to_le_bytes());
        assert_eq!(bytes[2], 0);
    }

    #[test]
    fn byte_sizes_match_the_layouts() {
        assert_eq!(ExclusiveSampleFormat::Float32.bytes_per_sample(), 4);
        assert_eq!(ExclusiveSampleFormat::Pcm24In32.bytes_per_sample(), 4);
        assert_eq!(ExclusiveSampleFormat::Pcm24Packed.bytes_per_sample(), 3);
        assert_eq!(ExclusiveSampleFormat::Pcm16.bytes_per_sample(), 2);
    }
}

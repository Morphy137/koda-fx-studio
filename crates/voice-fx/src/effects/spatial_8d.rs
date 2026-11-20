//! 8D spatial circular auto-panner effect (`Spatial8d`).
//!
//! [`Spatial8d`] orbits the voice smoothly around the listener's head using:
//! 1. **Equal-power stereo panning** driven by a circular LFO (`sin(theta)`).
//! 2. **Binaural Interaural Time Difference (ITD)** fractional micro-delay up to
//!    [`MAX_ITD_MS`] (~0.6 ms) on the far ear.
//! 3. **Pinna / head-shadow low-pass filtering** when the source orbits behind
//!    the head (`cos(theta) < 0`) as well as subtle shading on the far ear.
//! 4. **Early room reflections** controlled by `room_feel` (short cross-channel
//!    diffused taps) to externalize the orbit out of the center of the skull.
//!
//! On a **mono** buffer (1 channel), the processor still applies the front/back
//! head-shadow filter, subtle distance modulation and room reflection so the
//! orbiting motion remains audible without losing energy.
//!
//! * **Latency:** `0` frames.
//! * **Bypass:** when `mix == 0.0` and no ramp is active, the buffer is left
//!   untouched (bit-exact bypass).

use std::f32::consts::FRAC_PI_4;
use std::f64::consts::TAU;

use fs_dsp::param::FloatParam;
use fs_dsp::processor::{AudioBuffer, MAX_CHANNELS, ProcessSpec, Processor};
use fs_dsp::smoothing::SmoothedValue;

/// Slowest orbit speed, in hertz (one full revolution every 20 seconds).
pub const SPEED_MIN_HZ: f32 = 0.05;
/// Fastest orbit speed, in hertz (two revolutions per second).
pub const SPEED_MAX_HZ: f32 = 2.0;
/// Default orbit speed, in hertz (one revolution every 5 seconds).
pub const SPEED_DEFAULT_HZ: f32 = 0.2;
/// Minimum spatial orbit depth (`0.0` = centered).
pub const DEPTH_MIN: f32 = 0.0;
/// Maximum spatial orbit depth (`1.0` = full 360-degree binaural excursion).
pub const DEPTH_MAX: f32 = 1.0;
/// Default spatial orbit depth.
pub const DEPTH_DEFAULT: f32 = 0.9;
/// Minimum room externalization feel (`0.0` = anechoic dry orbit).
pub const ROOM_FEEL_MIN: f32 = 0.0;
/// Maximum room externalization feel (`1.0` = lush early room reflections).
pub const ROOM_FEEL_MAX: f32 = 1.0;
/// Default room externalization feel.
pub const ROOM_FEEL_DEFAULT: f32 = 0.35;
/// Default dry/wet mix (`0.0` = dry, `1.0` = full 8D orbit).
pub const DEFAULT_MIX: f32 = 1.0;

/// Time parameter changes take to glide to their targets, in seconds.
pub const SMOOTHING_SECONDS: f32 = 0.025;

const DEFAULT_SAMPLE_RATE_HZ: f32 = 48_000.0;
const MILLISECONDS_PER_SECOND: f32 = 1_000.0;
/// Maximum interaural time difference (~0.6 ms corresponds to human head radius ~8.75 cm).
const MAX_ITD_MS: f32 = 0.60;
/// Early reflection delay times in milliseconds (left, right, rear-cross).
const ROOM_TAP_LEFT_MS: f32 = 11.3;
const ROOM_TAP_RIGHT_MS: f32 = 17.9;
const ROOM_MAX_DELAY_MS: f32 = 24.0;
const ROOM_FEEDBACK: f32 = 0.28;
const ROOM_WET_GAIN: f32 = 0.38;
const ROOM_DAMPING_HZ: f32 = 3_800.0;

const HEAD_FRONT_CUTOFF_HZ: f32 = 18_500.0;
const HEAD_REAR_CUTOFF_HZ: f32 = 2_400.0;
const FAR_EAR_MIN_CUTOFF_HZ: f32 = 3_200.0;

const DENORMAL_FLOOR: f32 = 1.0e-20;
const INPUT_LIMIT: f32 = 1_000.0;
const STATE_LIMIT: f32 = 25_000.0;

/// Lock-free parameters for [`Spatial8d`]. Cloneable for the control thread.
#[derive(Debug, Clone)]
pub struct Spatial8dParams {
    /// Orbit rotation speed in hertz (`SPEED_MIN_HZ..=SPEED_MAX_HZ`).
    pub speed_hz: FloatParam,
    /// Orbit excursion and binaural depth (`DEPTH_MIN..=DEPTH_MAX`).
    pub depth: FloatParam,
    /// Early-reflection room externalization amount (`ROOM_FEEL_MIN..=ROOM_FEEL_MAX`).
    pub room_feel: FloatParam,
    /// Dry/wet blend (`0.0..=1.0`).
    pub mix: FloatParam,
}

impl Spatial8dParams {
    /// Creates parameters with default values. Allocates.
    pub fn new() -> Self {
        Self {
            speed_hz: FloatParam::new(SPEED_DEFAULT_HZ, SPEED_MIN_HZ, SPEED_MAX_HZ),
            depth: FloatParam::new(DEPTH_DEFAULT, DEPTH_MIN, DEPTH_MAX),
            room_feel: FloatParam::new(ROOM_FEEL_DEFAULT, ROOM_FEEL_MIN, ROOM_FEEL_MAX),
            mix: FloatParam::new(DEFAULT_MIX, 0.0, 1.0),
        }
    }
}

impl Default for Spatial8dParams {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, Clone)]
struct FractionalDelayLine {
    samples: Vec<f32>,
    mask: usize,
    max_delay_frames: usize,
    write_pos: usize,
}

impl FractionalDelayLine {
    fn new(max_delay_ms: f32, sample_rate: f32) -> Self {
        let max_delay_frames =
            ((max_delay_ms * sample_rate / MILLISECONDS_PER_SECOND).ceil() as usize).max(4);
        let capacity = (max_delay_frames + 4).next_power_of_two();
        Self {
            samples: vec![0.0; capacity],
            mask: capacity - 1,
            max_delay_frames,
            write_pos: 0,
        }
    }

    fn reset(&mut self) {
        self.samples.fill(0.0);
        self.write_pos = 0;
    }

    #[inline]
    fn push(&mut self, sample: f32) {
        self.samples[self.write_pos] = flush_denormal(sample.clamp(-STATE_LIMIT, STATE_LIMIT));
        self.write_pos = (self.write_pos + 1) & self.mask;
    }

    /// Reads `delay_frames >= 0.0` behind the *most recently pushed* sample.
    /// Must be called *after* `push` if `delay_frames == 0.0` should return the current sample.
    #[inline]
    fn read_after_push(&self, delay_frames: f32) -> f32 {
        let clamped = delay_frames.clamp(0.0, self.max_delay_frames as f32);
        let int_delay = clamped.floor() as usize;
        let frac = clamped - int_delay as f32;
        let latest = self.write_pos.wrapping_sub(1);
        let idx0 = latest.wrapping_sub(int_delay) & self.mask;
        let idx1 = latest.wrapping_sub(int_delay + 1) & self.mask;
        let s0 = self.samples[idx0];
        let s1 = self.samples[idx1];
        s0 + frac * (s1 - s0)
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct OnePoleLowPass {
    state: f32,
}

impl OnePoleLowPass {
    fn reset(&mut self) {
        self.state = 0.0;
    }

    #[inline]
    fn process(&mut self, input: f32, alpha: f32) -> f32 {
        self.state = flush_denormal(self.state + alpha * (input - self.state));
        self.state
    }
}

#[inline]
fn flush_denormal(value: f32) -> f32 {
    if value.abs() < DENORMAL_FLOOR {
        0.0
    } else {
        value
    }
}

#[inline]
fn sanitize_sample(sample: f32) -> f32 {
    if sample.is_finite() {
        sample.clamp(-INPUT_LIMIT, INPUT_LIMIT)
    } else {
        0.0
    }
}

#[inline]
fn sanitize_sample_rate(sample_rate: f32) -> f32 {
    if sample_rate.is_finite() && sample_rate > 0.0 {
        sample_rate
    } else {
        DEFAULT_SAMPLE_RATE_HZ
    }
}

#[inline]
fn cutoff_to_alpha(cutoff_hz: f32, sample_rate: f32) -> f32 {
    if cutoff_hz >= sample_rate * 0.49 {
        return 1.0;
    }
    let omega = TAU * f64::from(cutoff_hz.max(40.0)) / f64::from(sample_rate);
    (1.0 - (-omega).exp()).clamp(0.0, 1.0) as f32
}

/// 8D spatial circular auto-panner implementing [`Processor`].
///
/// Works on 1 or 2 channels at any block size with zero allocations on the
/// audio thread.
#[derive(Debug)]
pub struct Spatial8d {
    params: Spatial8dParams,
    sample_rate: f32,
    phase: f64,
    itd_lines: [FractionalDelayLine; MAX_CHANNELS],
    ear_filters: [OnePoleLowPass; MAX_CHANNELS],
    room_lines: [FractionalDelayLine; MAX_CHANNELS],
    room_dampers: [OnePoleLowPass; MAX_CHANNELS],
    room_alpha: f32,
    speed_hz: SmoothedValue,
    depth: SmoothedValue,
    room_feel: SmoothedValue,
    mix: SmoothedValue,
}

impl Spatial8d {
    /// Creates an 8D spatial panner with default parameters, prepared for 48 kHz. Allocates.
    pub fn new() -> Self {
        Self::with_params(Spatial8dParams::new())
    }

    /// Creates an 8D spatial panner controlled by `params`. Allocates.
    pub fn with_params(params: Spatial8dParams) -> Self {
        let speed = params.speed_hz.get();
        let depth = params.depth.get();
        let room = params.room_feel.get();
        let mix = params.mix.get();

        Self {
            params,
            sample_rate: DEFAULT_SAMPLE_RATE_HZ,
            phase: 0.0,
            itd_lines: [
                FractionalDelayLine::new(MAX_ITD_MS + 1.0, DEFAULT_SAMPLE_RATE_HZ),
                FractionalDelayLine::new(MAX_ITD_MS + 1.0, DEFAULT_SAMPLE_RATE_HZ),
            ],
            ear_filters: [OnePoleLowPass::default(); MAX_CHANNELS],
            room_lines: [
                FractionalDelayLine::new(ROOM_MAX_DELAY_MS, DEFAULT_SAMPLE_RATE_HZ),
                FractionalDelayLine::new(ROOM_MAX_DELAY_MS, DEFAULT_SAMPLE_RATE_HZ),
            ],
            room_dampers: [OnePoleLowPass::default(); MAX_CHANNELS],
            room_alpha: cutoff_to_alpha(ROOM_DAMPING_HZ, DEFAULT_SAMPLE_RATE_HZ),
            speed_hz: SmoothedValue::new(speed, SMOOTHING_SECONDS),
            depth: SmoothedValue::new(depth, SMOOTHING_SECONDS),
            room_feel: SmoothedValue::new(room, SMOOTHING_SECONDS),
            mix: SmoothedValue::new(mix, SMOOTHING_SECONDS),
        }
    }

    /// Returns a clone of the parameter handle for the control thread.
    pub fn params(&self) -> Spatial8dParams {
        self.params.clone()
    }

    fn follow_parameters(&mut self) {
        self.speed_hz.set_target(self.params.speed_hz.get());
        self.depth.set_target(self.params.depth.get());
        self.room_feel.set_target(self.params.room_feel.get());
        self.mix.set_target(self.params.mix.get());
    }
}

impl Default for Spatial8d {
    fn default() -> Self {
        Self::new()
    }
}

impl Processor for Spatial8d {
    fn prepare(&mut self, spec: &ProcessSpec) {
        self.sample_rate = sanitize_sample_rate(spec.sample_rate);
        self.itd_lines = [
            FractionalDelayLine::new(MAX_ITD_MS + 1.0, self.sample_rate),
            FractionalDelayLine::new(MAX_ITD_MS + 1.0, self.sample_rate),
        ];
        self.room_lines = [
            FractionalDelayLine::new(ROOM_MAX_DELAY_MS, self.sample_rate),
            FractionalDelayLine::new(ROOM_MAX_DELAY_MS, self.sample_rate),
        ];
        self.room_alpha = cutoff_to_alpha(ROOM_DAMPING_HZ, self.sample_rate);

        self.speed_hz.prepare(self.sample_rate);
        self.depth.prepare(self.sample_rate);
        self.room_feel.prepare(self.sample_rate);
        self.mix.prepare(self.sample_rate);

        self.speed_hz.set_target(self.params.speed_hz.get());
        self.depth.set_target(self.params.depth.get());
        self.room_feel.set_target(self.params.room_feel.get());
        self.mix.set_target(self.params.mix.get());

        self.speed_hz.snap_to_target();
        self.depth.snap_to_target();
        self.room_feel.snap_to_target();
        self.mix.snap_to_target();

        self.reset();
    }

    fn process(&mut self, buffer: &mut AudioBuffer) {
        self.follow_parameters();
        let frames = buffer.frames();
        if !self.mix.is_smoothing() && self.mix.current() == 0.0 {
            self.speed_hz.skip(frames);
            self.depth.skip(frames);
            self.room_feel.skip(frames);
            return;
        }

        let sr = self.sample_rate;
        let inv_sr = 1.0 / f64::from(sr);
        let frames_per_ms = sr / MILLISECONDS_PER_SECOND;
        let max_itd_frames = MAX_ITD_MS * frames_per_ms;
        let tap_l_frames = ROOM_TAP_LEFT_MS * frames_per_ms;
        let tap_r_frames = ROOM_TAP_RIGHT_MS * frames_per_ms;
        let room_alpha = self.room_alpha;

        let (left, right) = buffer.split_stereo_mut();
        let has_right = !right.is_empty();

        for frame in 0..frames {
            let speed = self.speed_hz.next().clamp(SPEED_MIN_HZ, SPEED_MAX_HZ);
            let depth = self.depth.next().clamp(DEPTH_MIN, DEPTH_MAX);
            let room = self.room_feel.next().clamp(ROOM_FEEL_MIN, ROOM_FEEL_MAX);
            let mix = self.mix.next();

            let dry_left = sanitize_sample(left[frame]);
            let dry_right = if has_right {
                sanitize_sample(right[frame])
            } else {
                dry_left
            };

            let theta = self.phase * TAU;
            self.phase += f64::from(speed) * inv_sr;
            if self.phase >= 1.0 {
                self.phase -= self.phase.floor();
            }

            // Azimuth around the head: sin(theta) in [-1, 1] (left = -1, right = +1),
            // cos(theta) in [-1, 1] (front = +1, rear = -1).
            let azimuth_x = (theta.sin() as f32) * depth;
            let front_back = (theta.cos() as f32) * depth;

            // Rear factor in [0, 1]: 0 when in front, 1 when directly behind at full depth.
            let rear_shadow = (-front_back).max(0.0);
            let base_cutoff = HEAD_FRONT_CUTOFF_HZ
                * (HEAD_REAR_CUTOFF_HZ / HEAD_FRONT_CUTOFF_HZ).powf(rear_shadow);

            // Far-ear pinna shadow: when panned right (azimuth_x > 0), left ear is shaded;
            // when panned left (azimuth_x < 0), right ear is shaded.
            let left_shade = azimuth_x.max(0.0);
            let right_shade = (-azimuth_x).max(0.0);
            let cutoff_l = base_cutoff.min(
                HEAD_FRONT_CUTOFF_HZ
                    * (FAR_EAR_MIN_CUTOFF_HZ / HEAD_FRONT_CUTOFF_HZ).powf(left_shade),
            );
            let cutoff_r = base_cutoff.min(
                HEAD_FRONT_CUTOFF_HZ
                    * (FAR_EAR_MIN_CUTOFF_HZ / HEAD_FRONT_CUTOFF_HZ).powf(right_shade),
            );

            let alpha_l = cutoff_to_alpha(cutoff_l, sr);
            let alpha_r = cutoff_to_alpha(cutoff_r, sr);

            // ITD micro-delay: far ear arrives up to ~0.6 ms later.
            let delay_l = left_shade * max_itd_frames;
            let delay_r = right_shade * max_itd_frames;

            self.itd_lines[0].push(dry_left);
            self.itd_lines[1].push(dry_right);
            let delayed_l = self.itd_lines[0].read_after_push(delay_l);
            let delayed_r = self.itd_lines[1].read_after_push(delay_r);

            let filtered_l = self.ear_filters[0].process(delayed_l, alpha_l);
            let filtered_r = self.ear_filters[1].process(delayed_r, alpha_r);

            // Constant-power stereo pan law: angle in [0, pi/2].
            let pan_angle = (azimuth_x + 1.0) * FRAC_PI_4;
            let (gain_r, gain_l) = pan_angle.sin_cos();
            // Subtle rear distance attenuation (up to ~18% softer directly behind).
            let distance_gain = 1.0 - 0.18 * rear_shadow;

            let direct_l = filtered_l * gain_l * distance_gain;
            let direct_r = filtered_r * gain_r * distance_gain;

            // Early room reflection network (cross-fed stereo taps).
            let prev_refl_l = self.room_lines[0].read_after_push(tap_l_frames);
            let prev_refl_r = self.room_lines[1].read_after_push(tap_r_frames);
            let damped_l = self.room_dampers[0].process(prev_refl_r, room_alpha);
            let damped_r = self.room_dampers[1].process(prev_refl_l, room_alpha);
            self.room_lines[0].push(direct_l + damped_l * ROOM_FEEDBACK);
            self.room_lines[1].push(direct_r + damped_r * ROOM_FEEDBACK);

            let room_gain = room * ROOM_WET_GAIN;
            let wet_left = direct_l + damped_l * room_gain;
            let wet_right = direct_r + damped_r * room_gain;

            if mix > 0.0 {
                if has_right {
                    left[frame] = if mix >= 1.0 {
                        wet_left
                    } else {
                        dry_left * (1.0 - mix) + wet_left * mix
                    };
                    right[frame] = if mix >= 1.0 {
                        wet_right
                    } else {
                        dry_right * (1.0 - mix) + wet_right * mix
                    };
                } else {
                    // On mono buffers, preserve front/back shadow, distance and early room
                    // reflection while adding a gentle orbital amplitude ripple so motion is clear.
                    let mono_orbit = (filtered_l * distance_gain * (1.0 - 0.25 * azimuth_x.abs()))
                        + 0.5 * (damped_l + damped_r) * room_gain;
                    left[frame] = if mix >= 1.0 {
                        mono_orbit
                    } else {
                        dry_left * (1.0 - mix) + mono_orbit * mix
                    };
                }
            }
        }
    }

    fn reset(&mut self) {
        self.phase = 0.0;
        for line in &mut self.itd_lines {
            line.reset();
        }
        for filter in &mut self.ear_filters {
            filter.reset();
        }
        for line in &mut self.room_lines {
            line.reset();
        }
        for damper in &mut self.room_dampers {
            damper.reset();
        }
        self.speed_hz.snap_to_target();
        self.depth.snap_to_target();
        self.room_feel.snap_to_target();
        self.mix.snap_to_target();
    }

    fn latency_frames(&self) -> usize {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_RATE_HZ: f32 = 48_000.0;
    const MAX_FRAMES: usize = 480;
    const SPEC: ProcessSpec = ProcessSpec {
        sample_rate: SAMPLE_RATE_HZ,
        max_block_frames: MAX_FRAMES,
        channels: 2,
    };

    fn make_spatial(
        speed_hz: f32,
        depth: f32,
        room_feel: f32,
        mix: f32,
        channels: usize,
    ) -> Spatial8d {
        let params = Spatial8dParams::new();
        params.speed_hz.set(speed_hz);
        params.depth.set(depth);
        params.room_feel.set(room_feel);
        params.mix.set(mix);
        let mut processor = Spatial8d::with_params(params);
        processor.prepare(&ProcessSpec { channels, ..SPEC });
        processor
    }

    fn run_mono(processor: &mut Spatial8d, input: &[f32], block_size: usize) -> Vec<f32> {
        let mut buffer = AudioBuffer::new(1, MAX_FRAMES);
        let mut output = Vec::with_capacity(input.len());
        for chunk in input.chunks(block_size) {
            buffer.set_frames(chunk.len());
            buffer.channel_mut(0).copy_from_slice(chunk);
            processor.process(&mut buffer);
            output.extend_from_slice(buffer.channel(0));
        }
        output
    }

    fn run_stereo(
        processor: &mut Spatial8d,
        left: &[f32],
        right: &[f32],
        block_size: usize,
    ) -> (Vec<f32>, Vec<f32>) {
        let mut buffer = AudioBuffer::new(2, MAX_FRAMES);
        let mut out_l = Vec::with_capacity(left.len());
        let mut out_r = Vec::with_capacity(right.len());
        for (cl, cr) in left.chunks(block_size).zip(right.chunks(block_size)) {
            buffer.set_frames(cl.len());
            buffer.channel_mut(0).copy_from_slice(cl);
            buffer.channel_mut(1).copy_from_slice(cr);
            processor.process(&mut buffer);
            out_l.extend_from_slice(buffer.channel(0));
            out_r.extend_from_slice(buffer.channel(1));
        }
        (out_l, out_r)
    }

    fn sine(frequency_hz: f32, peak: f32, frames: usize) -> Vec<f32> {
        (0..frames)
            .map(|i| {
                let phase = TAU * f64::from(frequency_hz) * i as f64 / f64::from(SAMPLE_RATE_HZ);
                peak * phase.sin() as f32
            })
            .collect()
    }

    fn rms(signal: &[f32]) -> f32 {
        let energy: f64 = signal.iter().map(|&s| f64::from(s) * f64::from(s)).sum();
        (energy / signal.len() as f64).sqrt() as f32
    }

    #[test]
    fn mix_zero_is_bit_exact_bypass() {
        let mut processor = make_spatial(1.0, 1.0, 0.8, 0.0, 1);
        assert_eq!(processor.latency_frames(), 0);
        let mut input = sine(440.0, 0.8, 1_000);
        input[0] = -0.0;
        let output = run_mono(&mut processor, &input, 128);
        for (out, inp) in output.iter().zip(&input) {
            assert_eq!(out.to_bits(), inp.to_bits());
        }
    }

    #[test]
    fn stereo_orbit_alternates_energy_between_left_and_right_ears() {
        // 1 Hz orbit -> quarter period = 12,000 frames (right ear peak),
        // three-quarter period = 36,000 frames (left ear peak).
        let mut processor = make_spatial(1.0, 1.0, 0.0, 1.0, 2);
        let input = sine(500.0, 0.6, 48_000);
        let (out_l, out_r) = run_stereo(&mut processor, &input, &input, 480);

        let right_quarter_l = rms(&out_l[10_000..14_000]);
        let right_quarter_r = rms(&out_r[10_000..14_000]);
        assert!(
            right_quarter_r > right_quarter_l * 2.5,
            "expected right ear dominant at T/4: L={right_quarter_l}, R={right_quarter_r}"
        );

        let left_quarter_l = rms(&out_l[34_000..38_000]);
        let left_quarter_r = rms(&out_r[34_000..38_000]);
        assert!(
            left_quarter_l > left_quarter_r * 2.5,
            "expected left ear dominant at 3T/4: L={left_quarter_l}, R={left_quarter_r}"
        );
    }

    #[test]
    fn head_shadow_attenuates_highs_when_orbiting_behind() {
        // At 1 Hz orbit: front is around frame 0..2000 and 46000..48000; rear is around frame 22000..26000.
        let mut processor = make_spatial(1.0, 1.0, 0.0, 1.0, 2);
        let input = sine(8_000.0, 0.5, 48_000);
        let (out_l, out_r) = run_stereo(&mut processor, &input, &input, 480);

        let front_energy = rms(&out_l[46_000..48_000]).hypot(rms(&out_r[46_000..48_000]));
        let rear_energy = rms(&out_l[23_000..25_000]).hypot(rms(&out_r[23_000..25_000]));
        assert!(
            rear_energy < front_energy * 0.55,
            "expected rear head-shadow attenuation at 8 kHz: front={front_energy}, rear={rear_energy}"
        );
    }

    #[test]
    fn room_feel_adds_early_reflection_tail() {
        let mut dry_orbit = make_spatial(0.2, 0.8, 0.0, 1.0, 2);
        let mut room_orbit = make_spatial(0.2, 0.8, 1.0, 1.0, 2);

        let mut impulse = vec![0.0_f32; 4_800];
        impulse[0] = 0.8;
        let (dry_l, _) = run_stereo(&mut dry_orbit, &impulse, &impulse, 480);
        let (room_l, _) = run_stereo(&mut room_orbit, &impulse, &impulse, 480);

        let tail_dry = rms(&dry_l[200..3_000]);
        let tail_room = rms(&room_l[200..3_000]);
        assert_eq!(tail_dry, 0.0);
        assert!(
            tail_room > 1e-4,
            "expected room reflection tail, got {tail_room}"
        );
    }

    #[test]
    fn silence_in_gives_silence_out() {
        let mut processor = make_spatial(0.5, 1.0, 0.8, 1.0, 2);
        let silence = vec![0.0; 2_400];
        let (out_l, out_r) = run_stereo(&mut processor, &silence, &silence, 240);
        assert!(out_l.iter().all(|&s| s == 0.0));
        assert!(out_r.iter().all(|&s| s == 0.0));
    }

    #[test]
    fn full_scale_and_extreme_inputs_stay_finite_and_bounded() {
        let mut processor = make_spatial(SPEED_MAX_HZ, DEPTH_MAX, ROOM_FEEL_MAX, 1.0, 2);
        let input: Vec<f32> = [
            1.0,
            -1.0,
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
            1.0e20,
            -1.0e20,
        ]
        .into_iter()
        .cycle()
        .take(2_000)
        .collect();
        let (out_l, out_r) = run_stereo(&mut processor, &input, &input, 200);
        assert!(
            out_l
                .iter()
                .all(|s| s.is_finite() && s.abs() <= STATE_LIMIT)
        );
        assert!(
            out_r
                .iter()
                .all(|s| s.is_finite() && s.abs() <= STATE_LIMIT)
        );
    }

    #[test]
    fn block_size_does_not_change_output() {
        let input = sine(400.0, 0.5, 2_000);
        let reference = run_mono(&mut make_spatial(0.6, 0.8, 0.4, 0.9, 1), &input, 480);
        for block in [1, 7, 64, 333] {
            let output = run_mono(&mut make_spatial(0.6, 0.8, 0.4, 0.9, 1), &input, block);
            assert_eq!(output, reference, "block size {block}");
        }
    }

    #[test]
    fn parameter_changes_are_click_free() {
        let mut processor = make_spatial(0.2, 0.2, 0.1, 0.0, 2);
        let params = processor.params();
        let input = sine(220.0, 0.5, 4_800);
        let (mut out_l, _) = run_stereo(&mut processor, &input[..1_200], &input[..1_200], 120);
        params.mix.set(1.0);
        params.speed_hz.set(1.5);
        params.depth.set(1.0);
        params.room_feel.set(0.8);
        let (rest_l, _) = run_stereo(&mut processor, &input[1_200..], &input[1_200..], 120);
        out_l.extend(rest_l);

        let max_step = out_l
            .windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0_f32, f32::max);
        assert!(max_step < 0.15, "largest step was {max_step}");
    }
}

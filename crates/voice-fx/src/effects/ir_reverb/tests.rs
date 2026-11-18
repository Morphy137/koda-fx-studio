use super::*;

const SAMPLE_RATE_HZ: f32 = 48_000.0;
const MAX_FRAMES: usize = 480;

/// Deterministic white noise in `[-1, 1)`.
struct Noise(u64);

impl Noise {
    fn next(&mut self) -> f32 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        ((self.0 >> 40) as f32 / (1u64 << 23) as f32) - 1.0
    }
}

fn noise(seed: u64, len: usize) -> Vec<f32> {
    let mut rng = Noise(seed);
    (0..len).map(|_| rng.next()).collect()
}

/// White noise under an exponential envelope reaching -60 dB after `decay_s`.
fn decaying_noise_ir(seconds: f32, decay_s: f32) -> Vec<f32> {
    let len = (seconds * SAMPLE_RATE_HZ) as usize;
    let mut rng = Noise(7);
    (0..len)
        .map(|i| {
            let t = i as f32 / SAMPLE_RATE_HZ;
            rng.next() * 10.0_f32.powf(-3.0 * t / decay_s)
        })
        .collect()
}

fn unit_energy(ir: &[f32]) -> Vec<f64> {
    let energy: f64 = ir.iter().map(|&s| f64::from(s).powi(2)).sum();
    let scale = 1.0 / energy.sqrt();
    ir.iter().map(|&s| f64::from(s) * scale).collect()
}

fn naive_convolution(input: &[f32], ir: &[f64]) -> Vec<f64> {
    (0..input.len())
        .map(|n| {
            let taps = ir.len().min(n + 1);
            (0..taps).map(|k| ir[k] * f64::from(input[n - k])).sum()
        })
        .collect()
}

fn make(mix: f32, pre_delay_ms: f32, channels: usize) -> (IrReverb, IrReverbControl) {
    let (mut reverb, control) = IrReverb::with_control();
    let params = control.params();
    params.mix.set(mix);
    params.pre_delay_ms.set(pre_delay_ms);
    reverb.prepare(&ProcessSpec {
        sample_rate: SAMPLE_RATE_HZ,
        max_block_frames: MAX_FRAMES,
        channels,
    });
    (reverb, control)
}

fn run(reverb: &mut IrReverb, input: &[f32], block: usize) -> Vec<f32> {
    let mut buffer = AudioBuffer::new(1, MAX_FRAMES);
    let mut out = Vec::with_capacity(input.len());
    for chunk in input.chunks(block) {
        buffer.set_frames(chunk.len());
        buffer.channel_mut(0).copy_from_slice(chunk);
        reverb.process(&mut buffer);
        out.extend_from_slice(buffer.channel(0));
    }
    out
}

/// Loads `ir` and runs silence until the crossfade has finished.
fn load_and_settle(reverb: &mut IrReverb, control: &mut IrReverbControl, ir: &[f32]) {
    control
        .load(Box::new(IrKernel::build(ir, SAMPLE_RATE_HZ).unwrap()))
        .unwrap();
    run(reverb, &vec![0.0; 6_000], 480);
    assert!(reverb.fade_pos.is_none(), "crossfade should have finished");
}

fn assert_close(actual: &[f32], expected: &[f64], tolerance: f64) {
    assert_eq!(actual.len(), expected.len());
    let scale = expected
        .iter()
        .fold(0.0_f64, |m, v| m.max(v.abs()))
        .max(1e-9);
    let worst = actual
        .iter()
        .zip(expected)
        .map(|(a, e)| (f64::from(*a) - e).abs())
        .fold(0.0_f64, f64::max);
    assert!(
        worst <= tolerance * scale,
        "worst error {worst} exceeds {tolerance} of peak {scale}"
    );
}

#[test]
fn unit_impulse_is_identity_when_fully_wet() {
    let (mut reverb, mut control) = make(1.0, 0.0, 1);
    load_and_settle(&mut reverb, &mut control, &[1.0]);
    let input = noise(1, 5_000);
    for block in [1, 37, 128, 480] {
        reverb.reset();
        let out = run(&mut reverb, &input, block);
        let expected: Vec<f64> = input.iter().map(|&v| f64::from(v)).collect();
        assert_close(&out, &expected, 1e-4);
    }
}

#[test]
fn delayed_impulse_is_a_delay() {
    for delay in [1_usize, 127, 128, 129, 1_500, 9_000, 20_000] {
        let (mut reverb, mut control) = make(1.0, 0.0, 1);
        let mut ir = vec![0.0; delay + 1];
        ir[delay] = 0.5;
        load_and_settle(&mut reverb, &mut control, &ir);
        reverb.reset();
        let input = noise(2, delay + 3_000);
        let out = run(&mut reverb, &input, 333);
        let expected: Vec<f64> = (0..input.len())
            .map(|n| {
                if n >= delay {
                    f64::from(input[n - delay])
                } else {
                    0.0
                }
            })
            .collect();
        assert_close(&out, &expected, 2e-4);
    }
}

#[test]
fn decaying_noise_matches_naive_convolution() {
    let ir = decaying_noise_ir(3.0, 1.5);
    let (mut reverb, mut control) = make(1.0, 0.0, 1);
    load_and_settle(&mut reverb, &mut control, &ir);
    reverb.reset();
    let input = noise(3, 30_000);
    let expected = naive_convolution(&input, &unit_energy(&ir));
    for block in [480, 100] {
        reverb.reset();
        let out = run(&mut reverb, &input, block);
        assert_close(&out, &expected, 5e-4);
    }
}

#[test]
fn pre_delay_shifts_the_wet_signal() {
    let (mut reverb, mut control) = make(1.0, 10.0, 1);
    load_and_settle(&mut reverb, &mut control, &[1.0]);
    reverb.reset();
    let input = noise(4, 3_000);
    let out = run(&mut reverb, &input, 480);
    let shift = 480; // 10 ms at 48 kHz
    let expected: Vec<f64> = (0..input.len())
        .map(|n| {
            if n >= shift {
                f64::from(input[n - shift])
            } else {
                0.0
            }
        })
        .collect();
    assert_close(&out, &expected, 1e-4);
}

#[test]
fn mix_blends_dry_and_wet() {
    let (mut reverb, mut control) = make(0.5, 0.0, 1);
    let mut ir = vec![0.0; 301];
    ir[300] = 1.0;
    load_and_settle(&mut reverb, &mut control, &ir);
    reverb.reset();
    let input = noise(5, 2_000);
    let out = run(&mut reverb, &input, 480);
    let expected: Vec<f64> = (0..input.len())
        .map(|n| {
            let wet = if n >= 300 {
                f64::from(input[n - 300])
            } else {
                0.0
            };
            0.5 * f64::from(input[n]) + 0.5 * wet
        })
        .collect();
    assert_close(&out, &expected, 1e-4);
}

#[test]
fn without_a_response_the_buffer_is_untouched() {
    let (mut reverb, _control) = make(1.0, 0.0, 1);
    let input = noise(6, 2_000);
    assert_eq!(run(&mut reverb, &input, 480), input);
    assert_eq!(reverb.latency_frames(), 0);
}

#[test]
fn clear_returns_to_bypass() {
    let (mut reverb, mut control) = make(1.0, 0.0, 1);
    load_and_settle(&mut reverb, &mut control, &decaying_noise_ir(0.5, 0.3));
    control.clear().unwrap();
    run(&mut reverb, &vec![0.0; 6_000], 480);
    let input = noise(8, 1_000);
    assert_eq!(run(&mut reverb, &input, 480), input);
}

#[test]
fn hostile_input_never_produces_nan() {
    let (mut reverb, mut control) = make(0.7, 5.0, 1);
    load_and_settle(&mut reverb, &mut control, &decaying_noise_ir(2.0, 1.0));
    let mut input = noise(9, 20_000);
    for i in (0..input.len()).step_by(997) {
        input[i] = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 1.0e9][i / 997 % 4];
    }
    let out = run(&mut reverb, &input, 480);
    assert!(out.iter().all(|s| s.is_finite()));
}

#[test]
fn stereo_channels_are_convolved_independently() {
    let (mut reverb, mut control) = make(1.0, 0.0, 2);
    let mut ir = vec![0.0; 201];
    ir[200] = 1.0;
    control
        .load(Box::new(IrKernel::build(&ir, SAMPLE_RATE_HZ).unwrap()))
        .unwrap();
    let left = noise(10, 2_000);
    let right = noise(11, 2_000);
    let mut buffer = AudioBuffer::new(2, MAX_FRAMES);
    let mut out_left = Vec::new();
    let mut out_right = Vec::new();
    for (l, r) in left.chunks(400).zip(right.chunks(400)) {
        buffer.set_frames(l.len());
        buffer.channel_mut(0).copy_from_slice(l);
        buffer.channel_mut(1).copy_from_slice(r);
        reverb.process(&mut buffer);
        out_left.extend_from_slice(buffer.channel(0));
        out_right.extend_from_slice(buffer.channel(1));
    }
    // The first blocks belong to the crossfade (60 ms), so check after it.
    for n in 3_000.min(left.len())..left.len() {
        assert_eq!(out_left[n], left[n - 200]);
        assert_eq!(out_right[n], right[n - 200]);
    }
}

#[test]
fn swapping_responses_is_click_free() {
    let (mut reverb, mut control) = make(1.0, 0.0, 1);
    load_and_settle(&mut reverb, &mut control, &decaying_noise_ir(1.0, 0.5));
    let sine: Vec<f32> = (0..40_000).map(|i| 0.5 * (i as f32 * 0.05).sin()).collect();
    let mut buffer = AudioBuffer::new(1, MAX_FRAMES);
    let mut out = Vec::new();
    for (index, chunk) in sine.chunks(480).enumerate() {
        if index == 40 {
            control
                .load(Box::new(
                    IrKernel::build(&decaying_noise_ir(2.0, 1.0), SAMPLE_RATE_HZ).unwrap(),
                ))
                .unwrap();
        }
        buffer.set_frames(chunk.len());
        buffer.channel_mut(0).copy_from_slice(chunk);
        reverb.process(&mut buffer);
        out.extend_from_slice(buffer.channel(0));
    }
    // A decaying-noise response is wideband, so compare the swap region with the steady state:
    // the largest step must not be far above what the steady state already produces.
    let max_step = |range: std::ops::Range<usize>| {
        out[range]
            .windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0_f32, f32::max)
    };
    let steady = max_step(10_000..19_000);
    let swap = max_step(19_200..24_000);
    assert!(swap < steady * 2.5, "swap step {swap} vs steady {steady}");
}

#[test]
fn builder_rejects_unusable_responses() {
    assert_eq!(
        IrKernel::build(&[], SAMPLE_RATE_HZ).unwrap_err(),
        IrError::Empty
    );
    assert_eq!(
        IrKernel::build(&[0.0; 100], SAMPLE_RATE_HZ).unwrap_err(),
        IrError::Silent
    );
    assert_eq!(
        IrKernel::build(&[1.0], 0.0).unwrap_err(),
        IrError::InvalidSampleRate
    );
}

#[test]
fn builder_caps_the_length() {
    let long = vec![0.1_f32; MAX_IR_FRAMES + 50_000];
    let kernel = IrKernel::build(&long, SAMPLE_RATE_HZ).unwrap();
    assert_eq!(kernel.frames(), MAX_IR_FRAMES);
    assert!((kernel.duration_s() - MAX_IR_SECONDS).abs() < 1e-3);
}

#[test]
fn trim_silence_removes_leading_and_trailing_silence() {
    let mut ir = vec![0.0; 1_000];
    ir.extend(noise(12, 500));
    ir.extend(vec![0.0; 2_000]);
    let trimmed = trim_silence(&ir);
    assert!(trimmed.len() < 700 && trimmed.len() > 490);
    assert_eq!(trim_silence(&[0.0; 10]).len(), 10);
}

#[test]
fn cpu_time_for_a_three_second_response() {
    let (mut reverb, mut control) = make(0.5, 0.0, 2);
    load_and_settle(&mut reverb, &mut control, &decaying_noise_ir(3.0, 1.5));
    let mut buffer = AudioBuffer::new(2, MAX_FRAMES);
    let blocks = 600; // 6 s of audio
    let mut worst = std::time::Duration::ZERO;
    let start = std::time::Instant::now();
    for block in 0..blocks {
        for ch in 0..2 {
            for (i, s) in buffer.channel_mut(ch).iter_mut().enumerate() {
                *s = ((block * 480 + i) as f32 * 0.03).sin() * 0.3;
            }
        }
        let t = std::time::Instant::now();
        reverb.process(&mut buffer);
        worst = worst.max(t.elapsed());
    }
    let total = start.elapsed();
    let budget = std::time::Duration::from_secs_f32(blocks as f32 * 480.0 / SAMPLE_RATE_HZ);
    println!("3 s IR, stereo: {total:?} for {budget:?} of audio, worst block {worst:?}");
    // Loose bounds: this only has to catch an order-of-magnitude regression.
    assert!(total < budget / 4, "{total:?} for {budget:?} of audio");
    assert!(
        worst < std::time::Duration::from_millis(8),
        "worst block {worst:?}"
    );
}

//! Behaviour of the post-chain mix: safety stage, bit-exact voice path, ducking, gains.

use fs_audio_engine::{
    DuckSettings, PostChainConfig, PostChainSource, PostMixSettings, PostMixer, SAFETY_KNEE,
};

const BLOCK: usize = 480;

/// A source that plays a fixed frame forever, or stays silent.
struct Steady {
    frame: [f32; 2],
    playing: bool,
}

impl PostChainSource for Steady {
    fn render(&mut self, out: &mut [[f32; 2]]) -> bool {
        if !self.playing {
            out.fill([0.0; 2]);
            return false;
        }
        out.fill(self.frame);
        true
    }
}

fn steady(left: f32, right: f32) -> Steady {
    Steady {
        frame: [left, right],
        playing: true,
    }
}

struct Mixed {
    cable: Vec<[f32; 2]>,
    monitor: Vec<[f32; 2]>,
}

/// Runs `blocks` blocks of `voice` constant through the mixer.
fn run(
    mixer: &mut PostMixer,
    source: &mut Steady,
    settings: &PostMixSettings,
    voice: f32,
    blocks: usize,
) -> Mixed {
    let mut all = Mixed {
        cable: Vec::new(),
        monitor: Vec::new(),
    };
    let voice = [voice; BLOCK];
    for _ in 0..blocks {
        let mut cable = [[0.0; 2]; BLOCK];
        let mut monitor = [[0.0; 2]; BLOCK];
        let written = mixer.process(
            &voice,
            Some(source),
            settings,
            &mut cable,
            Some(&mut monitor),
        );
        assert_eq!(written, BLOCK);
        all.cable.extend(cable);
        all.monitor.extend(monitor);
    }
    all
}

fn ducking(depth_db: f32, attack_ms: f32, release_ms: f32) -> PostMixSettings {
    let config = PostChainConfig {
        duck_enabled: true,
        duck_depth_db: depth_db,
        duck_attack_ms: attack_ms,
        duck_release_ms: release_ms,
        ..PostChainConfig::default()
    };
    PostMixSettings {
        duck: DuckSettings {
            enabled: config.duck_enabled,
            gain: 10f32.powf(-config.duck_depth_db / 20.0),
            attack_ms: config.duck_attack_ms,
            release_ms: config.duck_release_ms,
        },
        ..PostMixSettings::default()
    }
}

fn largest_step(samples: impl Iterator<Item = f32>) -> f32 {
    let mut previous: Option<f32> = None;
    let mut largest = 0.0f32;
    for sample in samples {
        if let Some(previous) = previous {
            largest = largest.max((sample - previous).abs());
        }
        previous = Some(sample);
    }
    largest
}

#[test]
fn voice_plus_source_never_exceeds_full_scale_on_the_cable_or_the_monitor() {
    let mut mixer = PostMixer::new(BLOCK);
    let settings = PostMixSettings {
        cable_source_gain: 4.0,
        monitor_source_gain: 4.0,
        monitor_voice_gain: 4.0,
        ..PostMixSettings::default()
    };
    for (voice, left, right) in [
        (1.0, 1.0, -1.0),
        (-1.0, -1.0, 1.0),
        (1.5, 0.9, 0.9),
        (0.9, 4.0, -4.0),
        (f32::MAX, 1.0, 1.0),
    ] {
        let mixed = run(&mut mixer, &mut steady(left, right), &settings, voice, 2);
        for frame in mixed.cable.iter().chain(&mixed.monitor) {
            assert!(
                frame[0].abs() <= 1.0 && frame[1].abs() <= 1.0,
                "{voice} {left} {right} -> {frame:?}"
            );
        }
    }
}

#[test]
fn nan_and_infinity_never_reach_the_output() {
    let mut mixer = PostMixer::new(4);
    let voice = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 0.1];
    let mut source = steady(f32::NAN, 0.2);
    let mut cable = [[0.0; 2]; 4];
    mixer.process(
        &voice,
        Some(&mut source),
        &PostMixSettings::default(),
        &mut cable,
        None,
    );
    assert!(
        cable
            .iter()
            .flatten()
            .all(|sample| sample.is_finite() && sample.abs() <= 1.0)
    );
}

#[test]
fn a_quiet_mix_passes_through_the_safety_stage_unchanged() {
    let mut mixer = PostMixer::new(BLOCK);
    let mixed = run(
        &mut mixer,
        &mut steady(0.2, -0.1),
        &PostMixSettings::default(),
        0.3,
        1,
    );
    let expected = [0.3f32 + 0.2, 0.3f32 + -0.1];
    assert!(mixed.cable.iter().all(|frame| *frame == expected));
    assert!(expected.iter().all(|sample| sample.abs() < SAFETY_KNEE));
}

#[test]
fn the_voice_is_bit_identical_when_nothing_plays_and_ducking_is_off() {
    let voice = [
        -0.0,
        1.25,
        f32::from_bits(1),
        0.3,
        -7.5,
        f32::MIN_POSITIVE,
        0.999_999,
    ];
    for ducking_enabled in [false, true] {
        let mut settings = PostMixSettings::default();
        settings.duck.enabled = ducking_enabled;
        for silent_source in [true, false] {
            let mut mixer = PostMixer::new(voice.len());
            let mut source = Steady {
                frame: [0.5, 0.5],
                playing: false,
            };
            let mut cable = [[9.0; 2]; 7];
            let mixed = if silent_source {
                mixer.process(&voice, Some(&mut source), &settings, &mut cable, None)
            } else {
                mixer.process(&voice, None, &settings, &mut cable, None)
            };
            assert_eq!(mixed, voice.len());
            for (frame, sample) in cable.iter().zip(voice) {
                assert_eq!(frame[0].to_bits(), sample.to_bits());
                assert_eq!(frame[1].to_bits(), sample.to_bits());
            }
        }
    }
}

#[test]
fn the_voice_is_bit_identical_again_once_the_ducking_has_fully_released() {
    let mut mixer = PostMixer::new(BLOCK);
    let settings = ducking(12.0, 5.0, 50.0);
    let mut source = steady(0.0, 0.0);
    run(&mut mixer, &mut source, &settings, 0.5, 4);
    assert!(mixer.duck_gain() < 0.3);
    source.playing = false;
    let mixed = run(&mut mixer, &mut source, &settings, 0.5, 100);
    assert_eq!(mixer.duck_gain(), 1.0);
    let tail = &mixed.cable[mixed.cable.len() - BLOCK..];
    assert!(
        tail.iter()
            .all(|f| f[0].to_bits() == 0.5f32.to_bits() && f[1].to_bits() == 0.5f32.to_bits())
    );
}

#[test]
fn ducking_off_never_lowers_the_voice_even_while_a_sound_plays() {
    let mut mixer = PostMixer::new(BLOCK);
    let mixed = run(
        &mut mixer,
        &mut steady(0.0, 0.0),
        &PostMixSettings::default(),
        0.5,
        3,
    );
    assert!(mixed.cable.iter().all(|f| *f == [0.5, 0.5]));
    assert_eq!(mixer.duck_gain(), 1.0);
}

#[test]
fn ducking_attack_follows_its_time_constant_and_reaches_the_depth() {
    let attack_ms = 10.0;
    let mut mixer = PostMixer::new(BLOCK);
    let settings = ducking(12.0, attack_ms, 200.0);
    let target = 10f32.powf(-12.0 / 20.0);
    // One block of 480 frames is exactly one 10 ms time constant.
    let mixed = run(&mut mixer, &mut steady(0.0, 0.0), &settings, 1.0, 1);
    let expected = 1.0 - (1.0 - target) * (1.0 - (-1.0f32).exp());
    let after_one = mixed.cable[BLOCK - 1][0];
    assert!(
        (after_one - expected).abs() < 0.01,
        "{after_one} vs {expected}"
    );
    let mixed = run(&mut mixer, &mut steady(0.0, 0.0), &settings, 1.0, 20);
    let settled = mixed.cable.last().unwrap()[0];
    assert!((settled - target).abs() < 1.0e-3, "{settled} vs {target}");
    assert_eq!(mixer.duck_gain(), settled);
}

#[test]
fn ducking_descends_monotonically_without_a_step() {
    let mut mixer = PostMixer::new(BLOCK);
    let settings = ducking(20.0, 20.0, 200.0);
    let mixed = run(&mut mixer, &mut steady(0.0, 0.0), &settings, 1.0, 10);
    let left: Vec<f32> = mixed.cable.iter().map(|f| f[0]).collect();
    assert!(left.windows(2).all(|pair| pair[1] <= pair[0]));
    assert!(largest_step(left.into_iter()) < 0.002);
}

#[test]
fn ducking_release_is_slower_than_the_attack_and_returns_to_unity() {
    let mut mixer = PostMixer::new(BLOCK);
    let settings = ducking(12.0, 5.0, 100.0);
    let mut source = steady(0.0, 0.0);
    run(&mut mixer, &mut source, &settings, 1.0, 6);
    let ducked = mixer.duck_gain();
    source.playing = false;
    // One release time constant is 4800 frames: 10 blocks.
    let mixed = run(&mut mixer, &mut source, &settings, 1.0, 10);
    let after_one = mixed.cable.last().unwrap()[0];
    let expected = 1.0 - (1.0 - ducked) * (-1.0f32).exp();
    assert!(
        (after_one - expected).abs() < 0.01,
        "{after_one} vs {expected}"
    );
    let mixed = run(&mut mixer, &mut source, &settings, 1.0, 120);
    assert_eq!(mixed.cable.last().unwrap()[0], 1.0);
    let left: Vec<f32> = mixed.cable.iter().map(|f| f[0]).collect();
    assert!(left.windows(2).all(|pair| pair[1] >= pair[0]));
}

#[test]
fn even_the_longest_release_returns_to_exact_unity() {
    let mut mixer = PostMixer::new(BLOCK);
    let settings = ducking(40.0, 1.0, 5_000.0);
    let mut source = steady(0.0, 0.0);
    run(&mut mixer, &mut source, &settings, 0.5, 2);
    assert!(mixer.duck_gain() < 0.02);
    source.playing = false;
    // Ten time constants of 240 000 frames each.
    run(&mut mixer, &mut source, &settings, 0.5, 5_200);
    assert_eq!(mixer.duck_gain(), 1.0);
}

#[test]
fn the_ducked_voice_is_heard_in_the_monitor_too() {
    let mut mixer = PostMixer::new(BLOCK);
    let settings = ducking(20.0, 1.0, 100.0);
    let mixed = run(&mut mixer, &mut steady(0.0, 0.0), &settings, 0.8, 5);
    let monitor = mixed.monitor.last().unwrap()[0];
    assert!((monitor - 0.08).abs() < 1.0e-3, "{monitor}");
}

#[test]
fn cable_and_monitor_have_separate_source_gains() {
    let mut mixer = PostMixer::new(BLOCK);
    let settings = PostMixSettings {
        cable_source_gain: 0.5,
        monitor_source_gain: 2.0,
        monitor_voice_gain: 0.0,
        ..PostMixSettings::default()
    };
    let mixed = run(&mut mixer, &mut steady(0.2, -0.1), &settings, 0.0, 2);
    let cable = mixed.cable.last().unwrap();
    let monitor = mixed.monitor.last().unwrap();
    assert!((cable[0] - 0.1).abs() < 1.0e-6 && (cable[1] + 0.05).abs() < 1.0e-6);
    assert!((monitor[0] - 0.4).abs() < 1.0e-6 && (monitor[1] + 0.2).abs() < 1.0e-6);
}

#[test]
fn monitor_voice_and_source_are_independent() {
    let settings = PostMixSettings {
        monitor_voice_gain: 0.5,
        monitor_source_gain: 0.0,
        ..PostMixSettings::default()
    };
    let mut mixer = PostMixer::new(BLOCK);
    let mixed = run(&mut mixer, &mut steady(0.3, 0.3), &settings, 0.4, 2);
    assert!(
        mixed
            .monitor
            .last()
            .unwrap()
            .iter()
            .all(|s| (s - 0.2).abs() < 1.0e-6)
    );
    // The cable still has the whole voice plus source.
    assert!(
        mixed
            .cable
            .last()
            .unwrap()
            .iter()
            .all(|s| (s - 0.7).abs() < 1.0e-6)
    );

    let source_only = PostMixSettings {
        monitor_voice_gain: 0.0,
        monitor_source_gain: 1.0,
        ..PostMixSettings::default()
    };
    let mut mixer = PostMixer::new(BLOCK);
    let mixed = run(&mut mixer, &mut steady(0.3, 0.3), &source_only, 0.4, 2);
    assert!(
        mixed
            .monitor
            .last()
            .unwrap()
            .iter()
            .all(|s| (s - 0.3).abs() < 1.0e-6)
    );
}

#[test]
fn the_monitor_voice_without_a_source_is_just_the_scaled_voice() {
    let settings = PostMixSettings {
        monitor_voice_gain: 0.25,
        ..PostMixSettings::default()
    };
    let mut mixer = PostMixer::new(BLOCK);
    let mut idle = Steady {
        frame: [0.0; 2],
        playing: false,
    };
    let mixed = run(&mut mixer, &mut idle, &settings, 0.8, 2);
    assert!(
        mixed
            .monitor
            .last()
            .unwrap()
            .iter()
            .all(|s| (s - 0.2).abs() < 1.0e-6)
    );
    assert!(mixed.cable.iter().all(|f| *f == [0.8, 0.8]));
}

#[test]
fn a_boosted_monitor_voice_is_bent_below_full_scale_instead_of_clipped() {
    // +12 dB (the highest monitor gain) on a voice limited at -1 dBFS.
    let boost = 10f32.powf(12.0 / 20.0);
    let settings = PostMixSettings {
        monitor_voice_gain: boost,
        ..PostMixSettings::default()
    };
    let mut previous = 0.0;
    for voice_db in [-12.0f32, -9.0, -6.0, -1.0] {
        let voice = 10f32.powf(voice_db / 20.0);
        let mut mixer = PostMixer::new(BLOCK);
        let mut idle = Steady {
            frame: [0.0; 2],
            playing: false,
        };
        let mixed = run(&mut mixer, &mut idle, &settings, voice, 2);
        let expected = fs_audio_engine::safety_stage(voice * boost);
        assert!(voice * boost > SAFETY_KNEE && expected <= 1.0);
        assert!(
            expected >= previous,
            "louder input must not come out quieter"
        );
        previous = expected;
        assert!(mixed.monitor.iter().all(|f| *f == [expected; 2]));
        // The cable is not touched by the monitor gain.
        assert!(mixed.cable.iter().all(|f| *f == [voice; 2]));
    }
}

#[test]
fn a_unity_monitor_voice_stays_bit_identical_to_the_cable() {
    let mut mixer = PostMixer::new(BLOCK);
    let mut idle = Steady {
        frame: [0.0; 2],
        playing: false,
    };
    let voice = 0.95;
    let mixed = run(&mut mixer, &mut idle, &PostMixSettings::default(), voice, 2);
    assert!(mixed.monitor.iter().all(|f| *f == [voice; 2]));
    assert_eq!(mixed.monitor, mixed.cable);
}

#[test]
fn gain_changes_are_smoothed_not_stepped() {
    let mut mixer = PostMixer::new(BLOCK);
    let mut source = steady(0.5, 0.5);
    let loud = PostMixSettings::default();
    run(&mut mixer, &mut source, &loud, 0.0, 2);
    let quiet = PostMixSettings {
        cable_source_gain: 0.0,
        ..PostMixSettings::default()
    };
    let mixed = run(&mut mixer, &mut source, &quiet, 0.0, 8);
    assert!(largest_step(mixed.cable.iter().map(|f| f[0])) < 0.01);
    assert!(mixed.cable.last().unwrap()[0].abs() < 1.0e-3);
}

#[test]
fn the_mix_adds_no_latency() {
    let mut mixer = PostMixer::new(8);
    let mut voice = [0.0; 8];
    voice[3] = 0.25;
    let mut source = steady(0.125, 0.125);
    let mut cable = [[0.0; 2]; 8];
    mixer.process(
        &voice,
        Some(&mut source),
        &PostMixSettings::default(),
        &mut cable,
        None,
    );
    assert_eq!(cable[0], [0.125, 0.125]);
    assert_eq!(cable[2], [0.125, 0.125]);
    assert_eq!(cable[3], [0.375, 0.375]);
}

#[test]
fn blocks_are_limited_to_the_shortest_buffer_and_the_capacity() {
    let mut mixer = PostMixer::new(4);
    let mut cable = [[9.0; 2]; 8];
    let written = mixer.process(
        &[0.1; 8],
        None,
        &PostMixSettings::default(),
        &mut cable,
        None,
    );
    assert_eq!(written, 4);
    assert_eq!(cable[4], [9.0, 9.0]);
    let mut short = [[0.0; 2]; 2];
    let mut monitor = [[0.0; 2]; 1];
    let written = mixer.process(
        &[0.1; 8],
        None,
        &PostMixSettings::default(),
        &mut short,
        Some(&mut monitor),
    );
    assert_eq!(written, 1);
}

#[test]
fn the_config_is_clamped_and_never_non_finite() {
    let wild = PostChainConfig {
        cable_gain: f32::NAN,
        monitor_gain: 99.0,
        monitor_enabled: true,
        duck_enabled: true,
        duck_depth_db: 1.0e9,
        duck_attack_ms: -3.0,
        duck_release_ms: f32::INFINITY,
    }
    .sanitised();
    assert_eq!(wild.cable_gain, PostChainConfig::default().cable_gain);
    assert_eq!(wild.monitor_gain, fs_audio_engine::MAX_SOURCE_GAIN);
    assert_eq!(wild.duck_depth_db, fs_audio_engine::MAX_DUCK_DEPTH_DB);
    assert_eq!(wild.duck_attack_ms, fs_audio_engine::MIN_DUCK_TIME_MS);
    assert_eq!(
        wild.duck_release_ms,
        PostChainConfig::default().duck_release_ms
    );
    assert!(wild.monitor_enabled && wild.duck_enabled);
    assert!(!PostChainConfig::default().duck_enabled);
    assert!(!PostChainConfig::default().monitor_enabled);
}

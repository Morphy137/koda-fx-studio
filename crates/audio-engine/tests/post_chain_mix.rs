use fs_audio_engine::{PostChainMix, mix_post_chain};

#[test]
fn mixes_stereo_independently_to_cable_and_monitor_with_ducking() {
    let voice = [0.8, -0.25];
    let extra = [[0.4, -0.2], [0.0, 0.5]];
    let mut cable = [[0.0; 2]; 2];
    let mut monitor = [[0.0; 2]; 2];
    mix_post_chain(
        &voice,
        &extra,
        &mut cable,
        &mut monitor,
        PostChainMix {
            cable_extra_gain: 1.0,
            monitor_extra_gain: 0.5,
            voice_duck_gain: 0.5,
            monitor_voice: false,
            monitor_extra: true,
        },
    );
    assert_eq!(cable, [[0.8, 0.2], [-0.125, 0.375]]);
    assert_eq!(monitor, [[0.2, -0.1], [0.0, 0.25]]);
}

#[test]
fn idle_is_bit_identical_and_monitor_defaults_off() {
    let voice = [-0.0, 1.25, f32::from_bits(1)];
    let mut cable = [[0.0; 2]; 3];
    let mut monitor = [[1.0; 2]; 3];
    mix_post_chain(
        &voice,
        &[[0.0; 2]; 3],
        &mut cable,
        &mut monitor,
        PostChainMix::default(),
    );
    for (frame, sample) in cable.iter().zip(voice) {
        assert_eq!(frame[0].to_bits(), sample.to_bits());
        assert_eq!(frame[1].to_bits(), sample.to_bits());
    }
    assert_eq!(monitor, [[0.0; 2]; 3]);
}

#[test]
fn clips_only_active_sums_and_handles_short_buffers() {
    let mut cable = [[9.0; 2]; 2];
    let mut monitor = [[9.0; 2]; 2];
    mix_post_chain(
        &[0.9],
        &[[0.9, -2.0]],
        &mut cable,
        &mut monitor,
        PostChainMix {
            monitor_voice: true,
            monitor_extra: true,
            ..PostChainMix::default()
        },
    );
    assert_eq!(cable[0], [1.0, -1.0]);
    assert_eq!(monitor[0], [1.0, -1.0]);
    assert_eq!(cable[1], [9.0; 2]);
    assert_eq!(monitor[1], [9.0; 2]);
}

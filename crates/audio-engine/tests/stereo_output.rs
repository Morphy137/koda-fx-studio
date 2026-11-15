use fs_audio_engine::{PostChainMix, SampleFormat, mix_post_chain, write_stereo_frames};

#[test]
fn mixed_stereo_survives_pcm24_device_encoding() {
    let mut cable = [[0.0; 2]; 2];
    let mut monitor = [[0.0; 2]; 2];
    mix_post_chain(
        &[0.0, 0.0],
        &[[1.0, -1.0], [0.5, 0.0]],
        &mut cable,
        &mut monitor,
        PostChainMix::default(),
    );
    let mut bytes = [0; 12];
    assert_eq!(
        write_stereo_frames(SampleFormat::Pcm24Packed, &cable, &mut bytes),
        2
    );
    assert_eq!(bytes, [255, 255, 127, 1, 0, 128, 0, 0, 64, 0, 0, 0]);
    assert_eq!(monitor, [[0.0; 2]; 2]);
}

#[test]
fn float_encoding_sanitises_channels_and_zeroes_partial_frame() {
    let mut bytes = [0xff; 11];
    let frames = [[f32::NAN, -2.0], [0.5, 1.0]];
    assert_eq!(
        write_stereo_frames(SampleFormat::Float32, &frames, &mut bytes),
        1
    );
    assert_eq!(&bytes[..4], &0.0_f32.to_le_bytes());
    assert_eq!(&bytes[4..8], &(-1.0_f32).to_le_bytes());
    assert_eq!(&bytes[8..], &[0; 3]);
}

#[test]
fn pcm16_encoding_pads_remaining_complete_frames() {
    let mut bytes = [0xff; 8];
    assert_eq!(
        write_stereo_frames(SampleFormat::Pcm16, &[[1.0, -1.0]], &mut bytes),
        1
    );
    assert_eq!(bytes, [255, 127, 1, 128, 0, 0, 0, 0]);
}

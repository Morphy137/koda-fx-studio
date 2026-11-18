use fs_soundboard::player::{COMMAND_QUEUE_CAPACITY, FADE_FRAMES};
use fs_soundboard::{
    BYTES_PER_FRAME, ControlError, Controller, MAX_SOUND_FRAMES, MAX_SOUNDS, MAX_TOTAL_SOUND_BYTES,
    MAX_VOICES, MAX_VOLUME, PlayMode, Player, SAMPLE_RATE, SHORT_SOUND_FRAMES, SoundBuffer,
    SoundSettings, controller, player,
};
use std::sync::Arc;

const BLOCK: usize = 480;

fn constant(frames: usize, value: f32) -> SoundBuffer {
    vec![[value, -value]; frames].into()
}

fn settings(mode: PlayMode) -> SoundSettings {
    SoundSettings {
        mode,
        ..SoundSettings::default()
    }
}

/// Renders `frames` frames in blocks of `BLOCK` and returns them.
fn render(player: &mut Player, frames: usize) -> Vec<[f32; 2]> {
    let mut all = Vec::with_capacity(frames);
    let mut remaining = frames;
    while remaining > 0 {
        let size = remaining.min(BLOCK);
        let mut block = vec![[9.0; 2]; size];
        player.render(&mut block);
        all.extend(block);
        remaining -= size;
    }
    all
}

fn rig_with(id: u32, buffer: SoundBuffer, mode: PlayMode) -> (Controller, Player) {
    let (mut controller, player) = player();
    controller.load(id, buffer, settings(mode)).unwrap();
    (controller, player)
}

/// Largest sample-to-sample step inside `frames` (the first frame has no predecessor here; a
/// stream starting from silence is covered because its first frame is the first fade step).
fn largest_step(frames: &[[f32; 2]]) -> f32 {
    let mut previous = frames.first().copied().unwrap_or([0.0; 2]);
    let mut largest = 0.0f32;
    for frame in frames {
        largest = largest
            .max((frame[0] - previous[0]).abs())
            .max((frame[1] - previous[1]).abs());
        previous = *frame;
    }
    largest
}

/// The ramp of one fade is 1/FADE_FRAMES per frame; allow some slack, never a click.
const MAX_STEP: f32 = 2.0 / FADE_FRAMES as f32;

#[test]
fn an_idle_player_renders_silence_and_reports_it() {
    let (_controller, mut player) = player();
    let mut block = [[3.0; 2]; 64];
    assert!(!player.render(&mut block));
    assert!(block.iter().all(|frame| *frame == [0.0, 0.0]));
}

#[test]
fn has_at_least_eight_voices() {
    const { assert!(MAX_VOICES >= 8) };
}

#[test]
fn a_one_shot_plays_to_the_end_then_releases_its_voice() {
    let (mut controller, mut player) = rig_with(1, constant(2_000, 0.5), PlayMode::OneShot);
    let reader = controller.playback();
    controller.play(1).unwrap();
    let out = render(&mut player, 1_000);
    assert!(reader.is_playing(1));
    assert!((out[900][0] - 0.5).abs() < 1e-6);
    assert!((out[900][1] + 0.5).abs() < 1e-6);
    let out = render(&mut player, 2_000);
    assert!(!reader.is_playing(1));
    assert!(out[1_200..].iter().all(|frame| *frame == [0.0, 0.0]));
    assert!(!reader.any_playing());
}

#[test]
fn playing_an_unloaded_sound_is_an_error_and_changes_nothing() {
    let (mut controller, mut player) = player();
    assert_eq!(controller.play(5), Err(ControlError::UnknownSound(5)));
    assert_eq!(controller.stop(5), Err(ControlError::UnknownSound(5)));
    assert_eq!(controller.toggle(5), Err(ControlError::UnknownSound(5)));
    assert_eq!(
        controller.set_volume(5, 1.0),
        Err(ControlError::UnknownSound(5))
    );
    assert_eq!(controller.unload(5), Err(ControlError::UnknownSound(5)));
    assert!(!player.render(&mut [[0.0; 2]; 16]));
}

#[test]
fn polyphony_is_limited_to_the_voice_count_and_counted() {
    let (mut controller, mut player) = player();
    let buffer = constant(48_000, 0.01);
    let sounds = MAX_VOICES as u32 + 3;
    for id in 0..sounds {
        controller
            .load(id, Arc::clone(&buffer), settings(PlayMode::OneShot))
            .unwrap();
        controller.play(id).unwrap();
    }
    let reader = controller.playback();
    render(&mut player, BLOCK);
    assert_eq!(reader.playing().count(), MAX_VOICES);
    assert_eq!(reader.rejected_plays(), 3);
    // A voice freed by a stop can be reused.
    controller.stop(0).unwrap();
    render(&mut player, 2 * FADE_FRAMES);
    assert!(!reader.is_playing(0));
    controller.play(MAX_VOICES as u32).unwrap();
    render(&mut player, BLOCK);
    assert!(reader.is_playing(MAX_VOICES as u32));
    assert_eq!(reader.playing().count(), MAX_VOICES);
}

#[test]
fn a_loop_wraps_until_stopped() {
    let (mut controller, mut player) = rig_with(1, constant(1_000, 0.5), PlayMode::Loop);
    let reader = controller.playback();
    controller.play(1).unwrap();
    let out = render(&mut player, 5_000);
    assert!(reader.is_playing(1));
    assert!(
        out[4_000..]
            .iter()
            .all(|frame| (frame[0] - 0.5).abs() < 1e-6)
    );
    let state = reader.state_of(1).unwrap();
    assert_eq!(state.length_frames, 1_000);
    assert!(state.position_frames < 1_000);
    controller.stop(1).unwrap();
    let out = render(&mut player, 2 * FADE_FRAMES);
    assert!(!reader.is_playing(1));
    assert_eq!(*out.last().unwrap(), [0.0, 0.0]);
}

#[test]
fn a_loop_follows_the_trim_window() {
    let mut data = vec![[0.1, 0.1]; 500];
    data.extend(vec![[0.6, 0.6]; 500]);
    data.extend(vec![[0.9, 0.9]; 500]);
    let (mut controller, mut player) = rig_with(1, data.into(), PlayMode::Loop);
    controller.set_trim(1, 500, Some(1_000)).unwrap();
    controller.play(1).unwrap();
    let out = render(&mut player, 4_000);
    assert!(out[600..].iter().all(|frame| (frame[0] - 0.6).abs() < 1e-6));
}

#[test]
fn toggle_mode_stops_on_the_second_press() {
    let (mut controller, mut player) = rig_with(1, constant(48_000, 0.5), PlayMode::Toggle);
    let reader = controller.playback();
    controller.play(1).unwrap();
    render(&mut player, BLOCK);
    assert!(reader.is_playing(1));
    controller.play(1).unwrap();
    render(&mut player, 2 * FADE_FRAMES);
    assert!(!reader.is_playing(1));
    controller.play(1).unwrap();
    render(&mut player, BLOCK);
    assert!(reader.is_playing(1));
}

#[test]
fn the_toggle_command_works_in_any_mode() {
    let (mut controller, mut player) = rig_with(1, constant(48_000, 0.5), PlayMode::OneShot);
    let reader = controller.playback();
    controller.toggle(1).unwrap();
    render(&mut player, BLOCK);
    assert!(reader.is_playing(1));
    controller.toggle(1).unwrap();
    render(&mut player, 2 * FADE_FRAMES);
    assert!(!reader.is_playing(1));
}

#[test]
fn pressing_a_one_shot_again_restarts_it_from_the_trim_start() {
    let ramp: SoundBuffer = (0..20_000)
        .map(|n| [n as f32 * 1.0e-5; 2])
        .collect::<Vec<_>>()
        .into();
    let (mut controller, mut player) = rig_with(1, ramp, PlayMode::OneShot);
    controller.set_trim(1, 2_000, None).unwrap();
    let reader = controller.playback();
    controller.play(1).unwrap();
    render(&mut player, 6_000);
    let before = reader.state_of(1).unwrap().position_frames;
    assert!(before > 5_000);
    controller.play(1).unwrap();
    render(&mut player, 4 * FADE_FRAMES);
    let after = reader.state_of(1).unwrap();
    assert!(after.position_frames < 4 * FADE_FRAMES, "{after:?}");
    // Still exactly one voice for the sound.
    assert_eq!(reader.playing().count(), 1);
}

#[test]
fn a_retrigger_restarts_the_content_without_layering_copies() {
    let mut data = vec![[0.25, 0.25]; 1_000];
    data.extend(vec![[0.5, 0.5]; 20_000]);
    let (mut controller, mut player) = rig_with(1, data.into(), PlayMode::OneShot);
    controller.play(1).unwrap();
    render(&mut player, 3_000);
    controller.play(1).unwrap();
    let out = render(&mut player, 2_000);
    // The restart passes through the 0.25 section again (never above the sum of the two).
    assert!(out.iter().any(|frame| (frame[0] - 0.25).abs() < 1e-6));
    assert!(out.iter().all(|frame| frame[0] <= 0.5 + 1e-6));
}

#[test]
fn trim_limits_playback_to_the_window() {
    let mut data = vec![[0.2, 0.2]; 500];
    data.extend(vec![[0.5, 0.5]; 1_000]);
    data.extend(vec![[0.9, 0.9]; 500]);
    let (mut controller, mut player) = rig_with(1, data.into(), PlayMode::OneShot);
    controller.set_trim(1, 500, Some(1_500)).unwrap();
    let reader = controller.playback();
    controller.play(1).unwrap();
    let out = render(&mut player, 600);
    let state = reader.state_of(1).unwrap();
    assert_eq!(state.length_frames, 1_000);
    let out2 = render(&mut player, 2_000);
    let all: Vec<_> = out.into_iter().chain(out2).collect();
    assert!(
        all.iter().all(|frame| frame[0] <= 0.5 + 1e-6),
        "left the window"
    );
    assert!(all.iter().any(|frame| (frame[0] - 0.5).abs() < 1e-6));
    let audible = all.iter().filter(|frame| frame[0] > 0.0).count();
    assert!((900..=1_000).contains(&audible), "{audible}");
    assert!(!reader.is_playing(1));
}

#[test]
fn an_invalid_trim_is_refused() {
    let (mut controller, _player) = rig_with(1, constant(1_000, 0.5), PlayMode::OneShot);
    assert_eq!(
        controller.set_trim(1, 500, Some(500)),
        Err(ControlError::InvalidValue)
    );
    assert_eq!(
        controller.set_trim(1, 2_000, None),
        Err(ControlError::InvalidValue)
    );
    assert_eq!(
        controller.set_trim(1, 600, Some(500)),
        Err(ControlError::InvalidValue)
    );
    assert!(controller.set_trim(1, 100, Some(9_999_999)).is_ok());
    assert_eq!(controller.settings(1).unwrap().trim_start_frames, 100);
}

#[test]
fn volume_scales_the_sound_and_changes_smoothly_while_playing() {
    let (mut controller, mut player) = rig_with(1, constant(96_000, 1.0), PlayMode::Loop);
    controller.play(1).unwrap();
    render(&mut player, 2_000);
    controller.set_volume(1, 0.25).unwrap();
    let out = render(&mut player, 4_800);
    assert!((out.last().unwrap()[0] - 0.25).abs() < 1e-3);
    assert!(largest_step(&out) < 0.01, "volume jumped");
    controller.set_volume(1, 100.0).unwrap();
    assert_eq!(controller.settings(1).unwrap().volume, MAX_VOLUME);
    assert_eq!(
        controller.set_volume(1, f32::NAN),
        Err(ControlError::InvalidValue)
    );
    assert_eq!(
        controller.set_volume(1, f32::INFINITY),
        Err(ControlError::InvalidValue)
    );
    controller.set_volume(1, -3.0).unwrap();
    assert_eq!(controller.settings(1).unwrap().volume, 0.0);
}

#[test]
fn the_initial_volume_applies() {
    let (mut controller, mut player) = player();
    let loud = SoundSettings {
        volume: 0.5,
        ..SoundSettings::default()
    };
    controller.load(1, constant(4_000, 1.0), loud).unwrap();
    controller.play(1).unwrap();
    let out = render(&mut player, 2_000);
    assert!((out[1_000][0] - 0.5).abs() < 1e-6);
}

#[test]
fn start_stop_retrigger_and_natural_end_never_click() {
    let (mut controller, mut player) = rig_with(1, constant(6_000, 1.0), PlayMode::OneShot);
    let mut stream = Vec::new();
    controller.play(1).unwrap();
    stream.extend(render(&mut player, 1_000)); // start
    controller.play(1).unwrap();
    stream.extend(render(&mut player, 1_500)); // retrigger
    controller.stop(1).unwrap();
    stream.extend(render(&mut player, 1_000)); // stop
    controller.play(1).unwrap();
    stream.extend(render(&mut player, 9_000)); // natural end
    assert!(stream.iter().any(|frame| frame[0] > 0.99));
    let step = largest_step(&stream);
    assert!(step <= MAX_STEP, "largest step {step}");
}

#[test]
fn a_trim_end_in_the_middle_of_a_signal_is_faded_out() {
    let (mut controller, mut player) = rig_with(1, constant(10_000, 1.0), PlayMode::OneShot);
    controller.set_trim(1, 0, Some(3_000)).unwrap();
    controller.play(1).unwrap();
    let out = render(&mut player, 5_000);
    assert!(largest_step(&out) <= MAX_STEP);
    assert_eq!(*out.last().unwrap(), [0.0, 0.0]);
}

#[test]
fn stop_all_fades_every_voice_out() {
    let (mut controller, mut player) = player();
    let buffer = constant(96_000, 0.3);
    for id in 0..4 {
        controller
            .load(id, Arc::clone(&buffer), settings(PlayMode::Loop))
            .unwrap();
        controller.play(id).unwrap();
    }
    let reader = controller.playback();
    render(&mut player, 1_000);
    assert_eq!(reader.playing().count(), 4);
    controller.stop_all().unwrap();
    let out = render(&mut player, 2 * FADE_FRAMES);
    assert!(!reader.any_playing());
    assert_eq!(*out.last().unwrap(), [0.0, 0.0]);
    assert!(largest_step(&out) <= 4.0 * 0.3 * MAX_STEP + 1e-6);
    assert!(!player.render(&mut [[0.0; 2]; 8]));
}

#[test]
fn state_reporting_tracks_position_and_length() {
    let (mut controller, mut player) = rig_with(7, constant(10_000, 0.1), PlayMode::OneShot);
    let reader = controller.playback();
    assert!(reader.state_of(7).is_none());
    controller.play(7).unwrap();
    render(&mut player, 2_000);
    let first = reader.state_of(7).unwrap();
    assert_eq!(first.sound, 7);
    assert_eq!(first.length_frames, 10_000);
    assert_eq!(first.position_frames, 2_000);
    render(&mut player, 3_000);
    assert_eq!(reader.state_of(7).unwrap().position_frames, 5_000);
    assert!(reader.any_playing());
    render(&mut player, 6_000);
    assert!(reader.state_of(7).is_none());
}

#[test]
fn the_reader_works_from_another_thread() {
    let (mut controller, mut player) = rig_with(1, constant(48_000, 0.1), PlayMode::Loop);
    controller.play(1).unwrap();
    render(&mut player, 480);
    let reader = controller.playback();
    let seen = std::thread::spawn(move || reader.state_of(1))
        .join()
        .unwrap();
    assert_eq!(seen.unwrap().position_frames, 480);
}

#[test]
fn unloading_a_playing_sound_fades_it_out_and_frees_its_memory_on_the_control_side() {
    let buffer = constant(48_000, 0.5);
    let weak = Arc::downgrade(&buffer);
    let (mut controller, mut player) = player();
    controller
        .load(1, buffer, settings(PlayMode::Loop))
        .unwrap();
    controller.play(1).unwrap();
    render(&mut player, 1_000);
    controller.unload(1).unwrap();
    assert!(!controller.is_loaded(1));
    let out = render(&mut player, 2 * FADE_FRAMES);
    assert!(largest_step(&out) <= MAX_STEP);
    assert_eq!(*out.last().unwrap(), [0.0, 0.0]);
    assert!(
        weak.upgrade().is_some(),
        "freed before the controller collected"
    );
    controller.collect();
    assert!(weak.upgrade().is_none(), "buffer leaked");
    assert_eq!(controller.loaded_bytes(), 0);
}

#[test]
fn a_finished_voice_hands_its_buffer_back_through_the_garbage_queue() {
    let buffer = constant(1_000, 0.5);
    let weak = Arc::downgrade(&buffer);
    let (mut controller, mut player) = player();
    controller
        .load(1, buffer, settings(PlayMode::OneShot))
        .unwrap();
    controller.play(1).unwrap();
    render(&mut player, 2_000);
    controller.unload(1).unwrap();
    render(&mut player, BLOCK);
    controller.collect();
    assert!(weak.upgrade().is_none());
}

#[test]
fn replacing_a_loaded_sound_fades_the_old_one_and_plays_the_new() {
    let (mut controller, mut player) = rig_with(1, constant(48_000, 0.5), PlayMode::OneShot);
    controller.play(1).unwrap();
    render(&mut player, 1_000);
    controller
        .load(1, constant(48_000, 0.25), settings(PlayMode::OneShot))
        .unwrap();
    assert_eq!(controller.loaded_count(), 1);
    render(&mut player, 2 * FADE_FRAMES);
    controller.play(1).unwrap();
    let out = render(&mut player, 2_000);
    assert!((out.last().unwrap()[0] - 0.25).abs() < 1e-6);
}

#[test]
fn mode_changes_apply_on_the_next_press() {
    let (mut controller, mut player) = rig_with(1, constant(1_000, 0.5), PlayMode::OneShot);
    controller.set_mode(1, PlayMode::Loop).unwrap();
    assert_eq!(controller.settings(1).unwrap().mode, PlayMode::Loop);
    let reader = controller.playback();
    controller.play(1).unwrap();
    render(&mut player, 5_000);
    assert!(reader.is_playing(1));
}

#[test]
fn load_limits_are_enforced_without_side_effects() {
    let (mut controller, _player) = player();
    assert_eq!(
        controller.load(1, constant(0, 0.0), SoundSettings::default()),
        Err(ControlError::Empty)
    );
    assert_eq!(
        controller.load(
            1,
            constant(MAX_SOUND_FRAMES + 1, 0.1),
            SoundSettings::default()
        ),
        Err(ControlError::TooLong)
    );
    let invalid = SoundSettings {
        volume: f32::NAN,
        ..SoundSettings::default()
    };
    assert_eq!(
        controller.load(1, constant(10, 0.1), invalid),
        Err(ControlError::InvalidValue)
    );
    assert_eq!(controller.loaded_count(), 0);
    assert_eq!(controller.loaded_bytes(), 0);
}

#[test]
fn the_total_memory_budget_is_enforced_and_unloading_returns_it() {
    let (mut controller, mut player) = player();
    let longest = constant(MAX_SOUND_FRAMES, 0.1); // one allocation shared by every load below
    let per_sound = MAX_SOUND_FRAMES * BYTES_PER_FRAME;
    let fit = MAX_TOTAL_SOUND_BYTES / per_sound;
    for id in 0..fit as u32 {
        controller
            .load(id, Arc::clone(&longest), SoundSettings::default())
            .unwrap();
        render(&mut player, 16); // keep the command queue drained
    }
    assert_eq!(controller.loaded_bytes(), fit * per_sound);
    assert_eq!(
        controller.load(99, Arc::clone(&longest), SoundSettings::default()),
        Err(ControlError::BudgetExceeded)
    );
    assert!(!controller.is_loaded(99));
    controller.unload(0).unwrap();
    assert!(
        controller
            .load(99, longest, SoundSettings::default())
            .is_ok()
    );
}

#[test]
fn the_sound_count_is_limited() {
    let (mut controller, mut player) = player();
    let tiny = constant(4, 0.1);
    for id in 0..MAX_SOUNDS as u32 {
        controller
            .load(id, Arc::clone(&tiny), SoundSettings::default())
            .unwrap();
        render(&mut player, 16);
    }
    assert_eq!(
        controller.load(MAX_SOUNDS as u32, tiny, SoundSettings::default()),
        Err(ControlError::TooManySounds)
    );
}

#[test]
fn a_full_command_queue_is_reported_and_recovers() {
    let (mut controller, mut player) = rig_with(1, constant(48_000, 0.1), PlayMode::OneShot);
    let mut accepted = 0;
    while controller.stop(1).is_ok() {
        accepted += 1;
        assert!(accepted <= 2 * COMMAND_QUEUE_CAPACITY, "queue never filled");
    }
    assert_eq!(controller.stop(1), Err(ControlError::QueueFull));
    player.render(&mut [[0.0; 2]; 16]);
    assert!(controller.stop(1).is_ok());
}

#[test]
fn attaching_a_new_player_reloads_the_sounds_and_disconnects_the_old_one() {
    let (mut controller, mut old_player) = rig_with(1, constant(48_000, 0.5), PlayMode::Loop);
    controller.set_volume(1, 0.5).unwrap();
    controller.play(1).unwrap();
    render(&mut old_player, 1_000);
    let reader = controller.playback();
    assert!(reader.is_playing(1));

    let mut new_player = controller.attach_player();
    assert!(!reader.any_playing(), "stale state survived");
    controller.play(1).unwrap();
    let out = render(&mut new_player, 4_800);
    assert!((out.last().unwrap()[0] - 0.25).abs() < 1e-3);
    // The old player no longer receives commands: it keeps looping while the new one stops.
    controller.stop(1).unwrap();
    assert!(render(&mut old_player, 4_800).last().unwrap()[0] > 0.2);
    assert_eq!(*render(&mut new_player, 4_800).last().unwrap(), [0.0, 0.0]);
}

#[test]
fn output_is_always_finite() {
    let mut data = vec![[0.5, 0.5]; 200];
    data[10] = [1.0e30, -1.0e30];
    let (mut controller, mut player) = rig_with(1, data.into(), PlayMode::Loop);
    controller.set_volume(1, MAX_VOLUME).unwrap();
    controller.play(1).unwrap();
    assert!(
        render(&mut player, 2_000)
            .iter()
            .all(|f| f[0].is_finite() && f[1].is_finite())
    );
}

#[test]
fn a_controller_without_a_player_records_everything_and_never_fills_a_queue() {
    let mut controller = controller();
    controller
        .load(1, constant(48_000, 0.5), settings(PlayMode::Loop))
        .unwrap();
    for _ in 0..3 * COMMAND_QUEUE_CAPACITY {
        controller.play(1).unwrap();
        controller.stop(1).unwrap();
    }
    controller.set_volume(1, 0.5).unwrap();
    assert!(controller.is_loaded(1));
    // The player attached later starts with the recorded sound and settings.
    let mut player = controller.attach_player();
    controller.play(1).unwrap();
    let out = render(&mut player, 4_800);
    assert!((out.last().unwrap()[0] - 0.25).abs() < 1e-3);
}

#[test]
fn commands_after_the_player_is_dropped_are_recorded_not_queued() {
    let (mut controller, player) = rig_with(1, constant(1_000, 0.5), PlayMode::OneShot);
    drop(player);
    for _ in 0..3 * COMMAND_QUEUE_CAPACITY {
        controller.play(1).unwrap();
    }
    controller.set_volume(1, 0.3).unwrap();
    assert_eq!(controller.settings(1).unwrap().volume, 0.3);
    let mut again = controller.attach_player();
    controller.play(1).unwrap();
    render(&mut again, 960);
    assert!(controller.playback().is_playing(1));
}

#[test]
fn a_sound_past_the_short_threshold_loads_plays_and_reports_its_size() {
    let (mut controller, mut player) = player();
    let frames = SHORT_SOUND_FRAMES + SAMPLE_RATE as usize;
    controller
        .load(7, constant(frames, 0.1), SoundSettings::default())
        .unwrap();
    assert_eq!(controller.loaded_frames(7), Some(frames));
    assert_eq!(controller.loaded_frames(8), None);
    controller.play(7).unwrap();
    render(&mut player, 64);
    let state = controller.playback().state_of(7).unwrap();
    assert_eq!(state.length_frames, frames);
    controller.unload(7).unwrap();
    assert_eq!(controller.loaded_frames(7), None);
    assert_eq!(controller.loaded_bytes(), 0);
}

//! Real-time soundboard playback.

use rtrb::{Consumer, Producer, RingBuffer};
use std::sync::Arc;
const VOICES: usize = 16;
const QUEUE: usize = 64;
pub struct Controller {
    commands: Producer<Command>,
    retired: Consumer<Arc<[f32]>>,
}
pub struct Player {
    commands: Consumer<Command>,
    retired: Producer<Arc<[f32]>>,
    voices: [Option<Voice>; VOICES],
    fade_frames: usize,
}
struct Voice {
    samples: Arc<[f32]>,
    pos: usize,
    gain: f32,
    looping: bool,
}
struct Command {
    samples: Arc<[f32]>,
    gain: f32,
    looping: bool,
}
pub fn player(fade_frames: usize) -> (Controller, Player) {
    let (commands, rx) = RingBuffer::new(QUEUE);
    let (retired, garbage) = RingBuffer::new(QUEUE);
    (
        Controller {
            commands,
            retired: garbage,
        },
        Player {
            commands: rx,
            retired,
            voices: std::array::from_fn(|_| None),
            fade_frames,
        },
    )
}
impl Controller {
    pub fn play_loop(&mut self, id: u64, samples: Arc<[f32]>, gain: f32) -> Result<(), Arc<[f32]>> {
        let _ = id;
        self.commands
            .push(Command {
                samples,
                gain,
                looping: true,
            })
            .map_err(|rtrb::PushError::Full(command)| command.samples)
    }
    pub fn play(&mut self, _id: u64, samples: Arc<[f32]>, gain: f32) -> Result<(), Arc<[f32]>> {
        self.commands
            .push(Command {
                samples,
                gain,
                looping: false,
            })
            .map_err(|rtrb::PushError::Full(command)| command.samples)
    }
    pub fn collect(&mut self) {
        while self.retired.pop().is_ok() {}
    }
}
impl Player {
    pub fn mix(&mut self, output: &mut [f32]) {
        for _ in 0..QUEUE {
            if self.retired.slots() == 0 {
                break;
            }
            let Ok(command) = self.commands.pop() else {
                break;
            };
            if let Some(slot) = self.voices.iter_mut().find(|v| v.is_none()) {
                *slot = Some(Voice {
                    samples: command.samples,
                    pos: 0,
                    gain: command.gain,
                    looping: command.looping,
                });
            } else if let Err(rtrb::PushError::Full(samples)) = self.retired.push(command.samples) {
                std::mem::forget(samples);
            }
        }
        for slot in &mut self.voices {
            if let Some(voice) = slot {
                for frame in output.chunks_exact_mut(2) {
                    if voice.pos >= voice.samples.len() / 2 {
                        if voice.looping && voice.samples.len() >= 2 {
                            voice.pos = 0;
                        } else {
                            break;
                        }
                    }
                    let index = voice.pos * 2;
                    let fade = if self.fade_frames == 0 {
                        1.0
                    } else {
                        ((voice.pos + 1) as f32 / self.fade_frames as f32).min(1.0)
                    };
                    frame[0] += voice.samples[index] * voice.gain * fade;
                    frame[1] += voice.samples[index + 1] * voice.gain * fade;
                    voice.pos += 1;
                }
            }
            if slot.as_ref().is_some_and(|voice| {
                voice.pos >= voice.samples.len() / 2 && (!voice.looping || voice.samples.len() < 2)
            }) && self.retired.slots() > 0
            {
                if let Some(voice) = slot.take() {
                    if let Err(rtrb::PushError::Full(samples)) = self.retired.push(voice.samples) {
                        std::mem::forget(samples);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn repeats_a_loop_across_block_boundaries() {
        let (mut control, mut player) = player(0);
        control
            .play_loop(7, Arc::from([1.0, -1.0, 0.5, -0.5]), 1.0)
            .unwrap();
        let mut first = [0.0; 6];
        player.mix(&mut first);
        assert_eq!(first, [1.0, -1.0, 0.5, -0.5, 1.0, -1.0]);
        let mut second = [0.0; 2];
        player.mix(&mut second);
        assert_eq!(second, [0.5, -0.5]);
    }
    #[test]
    fn fades_in_new_voice() {
        let (mut control, mut player) = player(2);
        control
            .play(1, Arc::from([1.0, 1.0, 1.0, 1.0]), 1.0)
            .unwrap();
        let mut output = [0.0; 4];
        player.mix(&mut output);
        assert_eq!(output, [0.5, 0.5, 1.0, 1.0]);
    }
    #[test]
    fn mixes_a_sound_into_stereo_output() {
        let (mut control, mut player) = player(0);
        control.play(1, Arc::from([0.5, -0.5]), 1.0).unwrap();
        let mut output = [0.0; 2];
        player.mix(&mut output);
        assert_eq!(output, [0.5, -0.5]);
    }
}

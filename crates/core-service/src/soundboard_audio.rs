//! The soundboard's audio side inside the service: the player controller that outlives engine
//! sessions, the post-chain mix settings, and the adapter that plugs the player into the engine.

use fs_audio_engine::{PostChainConfig, PostChainSource};
use fs_soundboard::{Controller, Player, controller};

/// Adapts the soundboard [`Player`] to the engine's post-chain hook.
pub(crate) struct SoundboardSource(Player);

impl SoundboardSource {
    pub(crate) fn new(player: Player) -> Self {
        Self(player)
    }
}

impl PostChainSource for SoundboardSource {
    fn render(&mut self, out: &mut [[f32; 2]]) -> bool {
        self.0.render(out)
    }
}

/// What the service keeps of the soundboard between engine sessions.
pub(crate) struct SoundboardAudio {
    pub(crate) controller: Controller,
    pub(crate) mix: PostChainConfig,
}

impl Default for SoundboardAudio {
    fn default() -> Self {
        Self {
            controller: controller(),
            mix: PostChainConfig::default(),
        }
    }
}

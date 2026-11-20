//! Colour effects: robot (ring modulation, bitcrusher), radio, echo, algorithmic reverb,
//! convolution reverb, 8D spatial orbit, underwater, shimmer reverb, reverse echo and the
//! channel vocoder.

pub mod bitcrusher;
pub mod delay;
pub mod ir_reverb;
pub mod radio;
pub mod reverb;
pub mod reverse_echo;
pub mod ring_mod;
pub mod shimmer;
pub mod spatial_8d;
pub mod underwater;
pub mod vocoder;

pub use bitcrusher::{Bitcrusher, BitcrusherParams};
pub use delay::{Delay, DelayParams};
pub use ir_reverb::{IrKernel, IrReverb, IrReverbControl, IrReverbParams};
pub use radio::{Radio, RadioParams};
pub use reverb::{BATHROOM, CATHEDRAL, CAVE, ROOM, Reverb, ReverbParams, ReverbSettings};
pub use reverse_echo::{ReverseEcho, ReverseEchoParams};
pub use ring_mod::{RingModParams, RingModulator};
pub use shimmer::{ShimmerReverb, ShimmerReverbParams};
pub use spatial_8d::{Spatial8d, Spatial8dParams};
pub use underwater::{Underwater, UnderwaterParams};
pub use vocoder::{Vocoder, VocoderParams};

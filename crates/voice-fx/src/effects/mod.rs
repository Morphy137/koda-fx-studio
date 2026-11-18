//! Colour effects: robot (ring modulation, bitcrusher), radio, echo, algorithmic reverb and
//! convolution reverb (roadmap tasks 4.3 to 4.6 and 5.6) and the channel vocoder.

pub mod bitcrusher;
pub mod delay;
pub mod ir_reverb;
pub mod radio;
pub mod reverb;
pub mod ring_mod;
pub mod vocoder;

pub use bitcrusher::{Bitcrusher, BitcrusherParams};
pub use delay::{Delay, DelayParams};
pub use ir_reverb::{IrKernel, IrReverb, IrReverbControl, IrReverbParams};
pub use radio::{Radio, RadioParams};
pub use reverb::{BATHROOM, CATHEDRAL, CAVE, ROOM, Reverb, ReverbParams, ReverbSettings};
pub use ring_mod::{RingModParams, RingModulator};
pub use vocoder::{Vocoder, VocoderParams};

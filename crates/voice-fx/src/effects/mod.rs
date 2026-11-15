//! Colour effects: robot (ring modulation, bitcrusher), radio, echo and algorithmic reverb
//! (roadmap tasks 4.3 to 4.6).

pub mod bitcrusher;
pub mod delay;
pub mod radio;
pub mod reverb;
pub mod ring_mod;

pub use bitcrusher::{Bitcrusher, BitcrusherParams};
pub use delay::{Delay, DelayParams};
pub use radio::{Radio, RadioParams};
pub use reverb::{BATHROOM, CATHEDRAL, CAVE, ROOM, Reverb, ReverbParams, ReverbSettings};
pub use ring_mod::{RingModParams, RingModulator};

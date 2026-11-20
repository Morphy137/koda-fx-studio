//! Colour effects: robot (ring modulation, bitcrusher), radio, echo, algorithmic reverb and
//! convolution reverb (roadmap tasks 4.3 to 4.6 and 5.6) and the channel vocoder.

pub mod bitcrusher;
pub mod bleep;
pub mod cyber_sweep;
pub mod delay;
pub mod ir_reverb;
pub mod packet_loss;
pub mod radio;
pub mod reverb;
pub mod reverse_echo;
pub mod ring_mod;
pub mod shimmer;
pub mod spatial_8d;
pub mod stutter;
pub mod tremolo;
pub mod underwater;
pub mod vintage_tape;
pub mod vocoder;
pub mod voice_synth;
pub mod wobble;

pub use bitcrusher::{Bitcrusher, BitcrusherParams};
pub use bleep::{Bleep, BleepParams};
pub use cyber_sweep::{CyberSweep, CyberSweepParams};
pub use delay::{Delay, DelayParams};
pub use ir_reverb::{IrKernel, IrReverb, IrReverbControl, IrReverbParams};
pub use packet_loss::{PacketLoss, PacketLossParams};
pub use radio::{Radio, RadioParams};
pub use reverb::{BATHROOM, CATHEDRAL, CAVE, ROOM, Reverb, ReverbParams, ReverbSettings};
pub use reverse_echo::{ReverseEcho, ReverseEchoParams};
pub use ring_mod::{RingModParams, RingModulator};
pub use shimmer::{ShimmerReverb, ShimmerReverbParams};
pub use spatial_8d::{Spatial8d, Spatial8dParams};
pub use stutter::{Stutter, StutterParams};
pub use tremolo::{Tremolo, TremoloParams};
pub use underwater::{Underwater, UnderwaterParams};
pub use vintage_tape::{VintageTape, VintageTapeParams};
pub use vocoder::{Vocoder, VocoderParams};
pub use voice_synth::{VoiceSynth, VoiceSynthParams};
pub use wobble::{Wobble, WobbleParams};

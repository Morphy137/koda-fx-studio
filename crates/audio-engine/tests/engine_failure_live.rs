//! Live check of the signal the application uses to rebuild a dead engine: when the processor
//! panics on the capture thread, the engine reports `Failed` while its supervisor stays alive.

#![cfg(windows)]

use std::time::{Duration, Instant};

use fs_audio_engine::{Engine, EngineConfig, EngineState};
use fs_dsp::processor::{AudioBuffer, ProcessSpec, Processor};

const BLOCKS_BEFORE_PANIC: u32 = 20;
const FAILURE_TIMEOUT: Duration = Duration::from_secs(10);

struct PanicsAfter(u32);

impl Processor for PanicsAfter {
    fn prepare(&mut self, _spec: &ProcessSpec) {}

    fn process(&mut self, _buffer: &mut AudioBuffer) {
        self.0 = self.0.saturating_sub(1);
        assert!(self.0 > 0, "test processor panics on purpose");
    }

    fn reset(&mut self) {}
}

#[test]
#[ignore = "needs a microphone and VB-Cable; renders silence-ish into CABLE Input"]
fn processor_panic_leaves_the_engine_failed_with_a_live_supervisor() {
    let engine = Engine::start(
        EngineConfig::default(),
        Box::new(PanicsAfter(BLOCKS_BEFORE_PANIC)),
    )
    .expect("engine starts");
    let deadline = Instant::now() + FAILURE_TIMEOUT;
    while engine.state() != EngineState::Failed && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(engine.state(), EngineState::Failed);
    assert!(
        engine.is_alive(),
        "the supervisor outlives the lost processor"
    );
    engine.stop();
}

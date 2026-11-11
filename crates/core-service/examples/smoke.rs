//! Hardware smoke test of `AudioService`: starts the engine with monitoring OFF (inaudible,
//! it only feeds the virtual cable), prints snapshots for a few seconds, then stops.
//!
//! ```text
//! cargo run -p fs-core-service --example smoke
//! ```

use std::thread;
use std::time::Duration;

use fs_core_service::AudioService;

const SNAPSHOT_COUNT: usize = 4;
const SNAPSHOT_INTERVAL: Duration = Duration::from_secs(1);

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut service = AudioService::new();
    println!("devices: {}", service.list_devices()?.len());
    service.start()?;
    service.start()?; // idempotent
    for _ in 0..SNAPSHOT_COUNT {
        thread::sleep(SNAPSHOT_INTERVAL);
        let snapshot = service.snapshot();
        let status = snapshot.engine.as_ref();
        println!(
            "running={} state={:?} cable_mode={:?} input_peak={:.4} monitor_enabled={} muted={:?} events={:?}",
            snapshot.running,
            status.map(|s| s.state),
            status.and_then(|s| s.cable.as_ref()).map(|c| c.mode),
            status.map_or(0.0, |s| s.input.peak),
            snapshot.settings.monitor_enabled,
            status.map(|s| s.hardware_muted),
            service.drain_events(),
        );
    }
    service.stop();
    service.stop();
    println!("stopped: running={}", service.is_running());
    Ok(())
}

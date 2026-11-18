//! Reads the real Listen state of this machine's capture endpoints. Needs Windows audio
//! devices, so it only runs on request: `cargo test -p fs-routing --test listen_hardware -- --ignored --nocapture`.
#![cfg(windows)]

use fs_routing::{WindowsBackend, Worker};

#[test]
#[ignore = "reads the live Windows capture endpoints"]
fn lists_listen_state_of_active_capture_endpoints() {
    let worker = Worker::spawn(WindowsBackend);
    let readings = worker
        .listen_readings()
        .expect("capture endpoints enumerate");
    for reading in &readings {
        println!(
            "{} [{}]: {:?}",
            reading.name, reading.endpoint_id, reading.setting
        );
    }
    assert!(
        readings.iter().all(|r| r.setting.is_ok()),
        "every endpoint reads: {readings:?}"
    );
}

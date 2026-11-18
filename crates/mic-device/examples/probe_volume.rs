//! Read-only probe: prints the capture volume range, level and mute of every active capture
//! endpoint. Changes nothing. Run with `cargo run -p fs-mic-device --example probe_volume`.

#[cfg(windows)]
fn main() {
    use fs_mic_device::{VolumeBackend, WindowsBackend, capture_endpoints};
    use std::sync::Arc;

    let endpoints = capture_endpoints().expect("list capture endpoints");
    let mut backend = WindowsBackend::new();
    for (id, name) in endpoints {
        match backend.bind(&id, Arc::new(|| {})) {
            Ok(binding) => println!(
                "{name}\n  id    {id}\n  range {:.2} .. {:.2} dB, step {:.4} dB\n  level {:.2} dB ({:.1} %), muted: {}",
                binding.range.min_db,
                binding.range.max_db,
                binding.range.step_db,
                binding.level.db,
                binding.level.scalar * 100.0,
                binding.level.muted
            ),
            Err(error) => println!("{name}\n  id    {id}\n  {error}"),
        }
    }
}

#[cfg(not(windows))]
fn main() {}

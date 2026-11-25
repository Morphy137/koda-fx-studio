# Phase 0 — Research and prototypes

**Status:** done (2026-11-11). Task 0.8 (RVC prototype) was moved to Phase 8 and closed there
(2026-11-19, voice AI discarded). Branch: `chore/phase-0-research`.

**Goal:** remove the technical unknowns before building anything: what the K688 exposes over USB,
what latency WASAPI allows, whether Discord captures the app's output when sharing the screen,
and whether per-process loopback works from Rust.

Primary sources: [`../research/phase-0.md`](../research/phase-0.md) (measurements, Spanish),
[`../protocol-k688.md`](../protocol-k688.md) (descriptors), [`../adr/0002-virtual-device-vb-cable.md`](../adr/0002-virtual-device-vb-cable.md).

## Tools built

All three are binary crates and workspace members (`Cargo.toml` `members`).

| Tool | Path | What it does |
|---|---|---|
| `fs-hid-monitor` | `tools/hid-monitor/src/main.rs` | `hidapi`, **read-only**: lists HID interfaces with their report descriptors and prints input reports as they arrive. Never writes. |
| `fs-latency-probe` | `tools/latency-probe/src/` | WASAPI prototype: `devices` (mix formats and `IAudioClient3` engine periods), `run` (capture → render with queue statistics, `--render-periods`, low-period mode), `cable-loop` (clicks into `CABLE Input`, detected on `CABLE Output`), `mute-watch` (UAC mute state vs. digital silence while touching the mute), `--exclusive-render` (allowed only on devices whose name contains "CABLE"). |
| `fs-loopback-probe` | `tools/loopback-probe/src/` | `ActivateAudioInterfaceAsync` with `AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK` in include and exclude-process-tree modes; level statistics and WAV dumps. |

A CI workflow (`.github/workflows/ci.yml`, task 0.9) was added at the same time: Windows runner,
frontend build and `npm run check`, `cargo fmt --check`, `cargo clippy -D warnings`,
`cargo test --workspace`.

## Findings that shaped the architecture

### WASAPI periods and latency

* `IAudioClient3` reports a **fixed 480-frame (10 ms) shared-mode period** on every endpoint of
  the reference machine (minimum = maximum). The low-period path brings nothing for capture; the
  engine block is 480 frames, which matches RNNoise's frame.
* `CABLE Input` accepts 128-frame (2.67 ms) periods in shared mode; the K688 and the headphones
  do not.
* Latency was estimated as *capture period + mean queue + render padding*. The first prototype
  filled the whole render buffer (42 ms); priming with one capture period plus one render request
  and keeping one render period queued (`--render-periods 1`) brought mic → `CABLE Input` to
  **22.6 ms** with no glitches in low-period mode.
* **VB-Cable's own delay dominates:** 61–73 ms in shared mode (`cable-loop`, 10 clicks per run).
  Its *Max Latency* setting (`3x 512`) made no measurable difference.
* Clock drift K688 ↔ VB-Cable: +0.04 samples/s over 60 s (small but non-zero, so Phase 1 still
  needs drift compensation).

### Discord and Stream Safe (task 0.6)

1. With the voice played into `CABLE Input` in **shared** mode and the owner muted in Discord,
   friends heard the voice through a full-screen share: Discord's capture includes whatever the
   app renders in shared mode.
2. `loopback-probe` confirmed the mechanism: per-process loopback captures a process's audio
   *whatever device it plays to*, so moving the monitor elsewhere does not help.
3. Experiment: render to `CABLE Input` in **exclusive** mode. The audio still reaches
   `CABLE Output` (10/10 clicks) but per-process loopback (include our PID, or exclude Discord)
   reads −120 dBFS, and the cable delay drops to **32–38 ms** (2 ms exclusive buffer).
4. Repeated in a real Discord call: not heard through the share.

**Decision (2026-11-11):** capture and monitor in shared mode, `CABLE Input` in exclusive mode.
`CABLE Input` accepts only 24-bit packed and 16-bit PCM in exclusive mode (not float32 nor
24-in-32), so the engine converts `f32` to 24-bit packed. The app becomes the sole writer of the
cable; it must handle `AUDCLNT_E_DEVICE_IN_USE` and `AUDCLNT_E_DEVICE_INVALIDATED`. The rule was
written into `AGENTS.md`. The monitor (shared, headphones) remains capturable: that is Phase 6's
"stream mode".

Latency budget fixed with data: ~21 ms mic → cable plus ~36 ms inside VB-Cable, about 57 ms to
Discord with an empty chain. The original "< 20 ms end to end" target was dropped.

### The K688 (tasks 0.1–0.3)

* USB 1.1 Full-Speed, UAC 1.0, **mono** capture (Windows duplicates it to two bit-identical
  channels), firmware 1.00, chip vendor `MV-SILICON`. There is a hardware direct-monitor path
  (mic → jack) with standard mute/volume.
* HID: `MI_03` is a generic 8-button consumer control; `MI_04` is an opaque 256-byte vendor
  tunnel with no interrupt endpoint. **Neither the touch mute nor the knobs emit HID reports**
  (30 s of monitoring while using them).
* `mute-watch`: the touch mute makes the capture stream **exact digital zeros** and does not
  change the UAC mute state. Digital silence is the only way to detect it.
* No official Fifine software is known, so there is nothing to capture (0.3 closed without a
  USB capture): the vendor channel stays read-only for good.

### Per-process loopback (task 0.5)

Works from Rust with `windows` 0.62 in both modes, 48 kHz float or 44.1 kHz PCM16 (the client
picks the format; `GetMixFormat`, `GetDevicePeriod` and `GetStreamLatency` return `E_NOTIMPL`).
Pitfalls recorded for later: silent processes deliver zeros without the silence flag, a missing
PID captures silence without error, new streams of the captured process cause ~20 ms clock gaps
without a discontinuity flag, and `PROPVARIANT` in `windows` 0.62 frees its content on drop, so a
borrowed activation blob must be wrapped in `ManuallyDrop`.

### Environment (task 0.7)

VB-Cable installed (`CABLE Input`, `CABLE In 16ch`, `CABLE Output`, all 48 kHz) and Elgato Wave
Link uninstalled; the app replaces it and depends on no overlapping software.

## Trade-offs

* **Exclusive cable vs. sharing it:** exclusive mode hides the voice from capture and halves the
  cable delay, at the cost of making Koda FX the only app that can write to `CABLE Input`.
* **No custom driver:** a test-signed driver would break kernel anti-cheats; an attestation-signed
  one needs an EV certificate (ADR 0002).

## Known limitations / open items from this phase

* Whether a *device* loopback of `CABLE Input` (not per-process) sees the exclusive stream was
  not verified.
* Whether including a root process captures its child processes was not verified.
* Cable delay figures vary between runs (shared mode 58–82 ms within one session).

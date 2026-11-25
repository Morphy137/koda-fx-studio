# Phase 7 — Microphone hardware (`crates/mic-device`)

**Status:** done (2026-11-18), owner-verified with the real K688. 7.1, 7.3 and 7.4 implemented;
7.2, 7.5 and 7.6 closed as discarded with reasons. The Discord check of the acceptance criterion
(mute never desyncs between microphone, app and Discord) has a written procedure
([`../research/mute-sync-verification.md`](../research/mute-sync-verification.md)) but is not
recorded as run. Done in three parallel sessions.

**Goal:** control what the active microphone exposes, read-only for anything model-specific, with
the app fully usable on audio alone.

## Generalisation to any microphone (2026-11-18)

Before this phase the app was effectively "K688 software". It was generalised: every capture
endpoint is treated the same, and K688 behaviour moved behind `MicProfile::FifineK688`, detected
by USB `VID_3142&PID_0068` (name only as a fallback; `crates/audio-engine/src/devices.rs`). The
profile enables exactly two quirks — channel 0 instead of a downmix, and hardware-mute detection
by digital silence — and never applies to other microphones. The repository was renamed at the
same time.

## 7.1 Capture level and mute of any microphone

* `crates/mic-device` (crate root, generic): `IAudioEndpointVolume` of the active capture endpoint.
  * `level.rs` — pure logic: the endpoint's dB range and step, clamp-and-snap, slider fraction
    mapping (the K688 reports 0–16 dB). Tested without hardware.
  * `worker.rs` — a thread that owns the COM objects and their change callback; callers use a
    channel with a 3 s timeout, so a hung driver call cannot block the UI. Own-echo filtering
    (`is_own_echo`) ignores notifications caused by the app's own writes.
  * `windows_backend.rs` — the real backend; `fake.rs` — in-memory backend for tests.
* `crates/core-service/src/mic_hardware.rs` follows the capture endpoint the engine uses, rebinds
  on hot-plug or a new choice, and reports *unsupported* for endpoints without a volume control.
* `app/src-tauri/src/mic_hardware.rs` polls at 150 ms and re-checks the followed endpoint every
  2 s, emitting `mic-hardware://changed` for changes made outside the app.
* UI: Windows level and mute on the gain card, synced both ways. This level sits **ahead** of the
  app's own software input gain, which stays a separate control.

## 7.3 Synchronised mute (K688 profile)

Phase 0 showed the touch mute only produces exact digital zeros: no UAC state change, no HID
report. So the app **reflects** the physical mute but cannot control it or its LED.

* Detection (`crates/audio-engine/src/silence.rs`): hysteresis — ≥ 100 ms of exact zeros means
  muted; ≥ 10 ms of mostly non-zero blocks means unmuted (a stray dither sample cannot flicker it).
  The UI hides the chip only after ~0.4 s unmuted to avoid flicker on rapid taps.
* **Voice gate** (`crates/audio-engine/src/mute_gate.rs`): while muted, the processed voice ramps
  linearly to silence over 10 ms right after the chain, whatever the effects still ring with;
  once closed, the chain is reset once, so reverb/delay tails and denoiser state never leak into
  the virtual microphone nor come back after the unmute.
* **Software mute** (`crates/core-service/src/mute_stage.rs`, Ctrl+M, tray): an always-inserted,
  never-bypassed stage after the output gain; bit-exact when idle, 10 ms linear ramps. Never
  persisted.
* Option **"Soundboard while muted"** (Settings › Behavior): by default sounds keep playing to the
  cable under either mute; with the option on they fade out on the cable (the local monitor is
  unaffected).

## 7.4 Device screen

* Read-only device details (`crates/routing/src/mic_info.rs`, `windows_mic_info.rs`;
  `core-service/src/mic_info.rs`): endpoint properties, the Configuration Manager device node
  (VID:PID, serial, firmware revision when exposed, attachment type), shared-mode mix format and
  the detected profile. Nothing is opened for streaming and no admin rights are needed. Verified
  with the K688.
* Gain with a guided "green zone" from the input meter (the knobs are analog/firmware-internal and
  cannot be read).
* Guided controls test (`ControlsTest.svelte`, needs the engine running): signal present, touch
  mute and Windows level steps, each marked as passed.
* Compact screen with foldable sections (`app/src/lib/screens/device/`).

## Discarded tasks

| Task | Reason |
|---|---|
| 7.2 HID reading of the physical controls | The K688 sends no HID reports for mute or knobs (Phase 0): nothing to read. |
| 7.5 K688 headphone jack as monitor output | No headphones are connected to the microphone; stays in the backlog. |
| 7.6 Writes to the vendor channel (LED, other commands) | No official software exists to capture commands from; blind writes risk bricking. `crates/mic-device/src/k688.rs` remains an empty placeholder and any future write must first be documented in `docs/protocol-k688.md` and gated behind an explicit expert flag. |

## Testing

* `crates/mic-device` unit tests with the fake backend (range mapping, snapping, timeouts, change
  events, own-echo filtering).
* Engine tests for silence detection and the voice gate (`silence.rs`, `mute_gate.rs`: ramp step
  bounded by `1/480` per sample at 48 kHz).
* `core-service/src/mute_stage.rs` tests (bit-exact idle path, ramp bounds).
* Owner check with the real K688: details, controls test, level and mute in both directions.

## Known limitations

* The physical mute LED cannot be driven from the app (out of the acceptance criterion).
* Microphones that implement mute as a UAC state (rather than digital silence) are handled by the
  generic Windows mute, not by the profile gate.

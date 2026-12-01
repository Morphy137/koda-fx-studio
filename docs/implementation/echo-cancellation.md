# Acoustic echo cancellation (AEC3)

**Status:** done (2026-11-25). Decision record: [ADR 0003](../adr/0003-echo-cancellation-aec3.md).

## Why

A real call showed the gap: a friend on the Gaming preset with speakers sent the other people's
voices back through his microphone. With Discord's own echo cancellation on it was fine, but our
own guidance (first-run "Apps" step, README) told users to turn it off. Koda FX now cancels echo
itself. Doing it inside Koda FX is also the only place it can work well: the gate, compressor and
voice effects change the echo non-linearly before Discord sees it, which defeats Discord's AEC.

## Pieces

```mermaid
flowchart LR
    subgraph PC["What the PC plays"]
        DISCORD["Discord, games,<br/>browser…"]
        KODA_OUT["Koda FX monitor<br/>and soundboard"]
    end
    DISCORD --> LB["process loopback<br/>EXCLUDE Koda FX tree<br/>(fs-audio-engine/reference.rs)"]
    KODA_OUT -. excluded .-> LB
    LB -->|"48 kHz float, gaps<br/>filled from QPC"| RING["SPSC ring<br/>0.5 s mono"]
    RING --> AL["aligner<br/>PI + Hermite<br/>(fs-echo-cancel)"]
    MIC["microphone"] --> AEC
    AL --> AEC["AEC3 (sonora)<br/>first chain slot"]
    AEC --> GAIN["input gain → … rest of the chain"]
```

| Part | Where | Thread |
|---|---|---|
| `LoopbackStream` (activation, format, packets with QPC) | `crates/audio-engine/src/sys/loopback.rs` | reference |
| `ReferenceCapture` (retry, gap filling, status atomics) | `crates/audio-engine/src/reference.rs` | reference (`fs-echo-reference`, MMCSS Pro Audio) |
| `ReferenceProducer` / `ReferenceStatus` | `crates/echo-cancel/src/reference.rs` | reference → audio |
| `ReferenceAligner` | `crates/echo-cancel/src/aligner.rs` | capture (audio) |
| `EchoCanceller` (`Processor`), `EchoCancelParams` | `crates/echo-cancel/src/canceller.rs` | capture (audio); control for strength |
| `Strength` → `EchoCanceller3Config` | `crates/echo-cancel/src/strength.rs` | control |
| Module wiring, meters, session lifetime | `crates/core-service/src/{modules,meters,echo_reference,service}.rs` | control |
| Module tile, editor, info, i18n | `app/src/lib/screens/voice/…`, `EchoCancelEditor.svelte` | UI |

## The reference

* **Process loopback, exclude mode** on `std::process::id()`. Measured in Phase 0: it captures
  every other process on every render endpoint and excludes the target's whole tree. Two
  consequences: the voice monitor and the soundboard (Koda FX's own output) never reach the
  reference, so the user's voice is never cancelled; and the reference does not depend on the
  output device, so it follows the Windows default (and any other device) with nothing to reopen.
* Opened as plain `WAVEFORMATEX` 48 kHz stereo float (Windows converts; `GetMixFormat` is not
  implemented on this client), event driven, 20 ms buffer. Downmixed to mono into the ring.
* **Clock gaps:** a process that opens a stream can make the loopback skip ~20 ms without a
  discontinuity flag (Phase 0). The thread compares each packet's QPC position with the expected
  one and pushes the missing frames as silence (tolerance 2 ms, at most 1 s), so the timeline the
  canceller sees stays continuous and the echo path delay does not jump.
* **Failure:** activation or stream errors set the status to `Retrying` (backoff 1 s → 10 s, reset
  after 5 s of healthy streaming) and tell the sink the stream is closed. `core-service` logs the
  state changes (`echo reference loopback running` / `… unavailable; retrying` with the HRESULT).
* The thread lives with the engine session: started in `open_session`, joined in `stop_session`.
  The ring belongs to the session's freshly assembled chain.

## Alignment (`aligner.rs`)

The reference and the microphone run on independent clocks and both arrive in 10 ms bursts. The
aligner reads the ring once per 10 ms frame with the design of the engine's drift compensator:

* target fill **720 frames (15 ms)**, sampled just before each read: one 10 ms packet lands
  between two 10 ms reads, so a read must find a whole frame (480, the hard floor), plus 240
  frames (5 ms) for the scheduling jitter between the loopback and capture threads; priming at
  960. It was 960 (20 ms) until the robustness audit: that could make the reference later than
  the echo of low-latency speakers, and AEC3 cannot cancel an echo that precedes its reference;
* PI loop on the low-passed fill (τ = 0.25 s), critically damped (`ωn = 0.5 rad/s`):
  `r = 1 + kp·e + ki·∫e`, `kp = 2ζωn/fs`, `ki = ωn²/fs`, clamped to ±0.5 %;
* 4-point Hermite interpolation at ratio `r`, so the echo path delay stays constant instead of
  stepping by one sample every few hundred ms;
* **underrun:** the rest of the frame is silence and the missing frames become a *debt* that is
  discarded when they arrive (a late packet never shifts the delay); a debt over 100 ms means
  the stream stopped and the aligner primes again;
* **overrun** over 4× target (the module was bypassed, so nobody read): resync to the target.

The ring adds ~15 ms to the reference. The echo must reach the microphone after its reference
reaches AEC3; with shared-mode playback latency (render buffer + device) plus the capture period
this holds in practice, and AEC3's delay estimator absorbs the rest.

**Measuring it:** `EchoCancelParams::alignment()` returns an `AlignmentStats` snapshot (AEC3's
delay estimate and ERLE, the aligner's low-passed fill in ms and read ratio, underruns, dropped
frames) with a one-line `Display` for logs. The aligner publishes its fill and ratio through two
relaxed atomic stores per frame; the snapshot and any logging happen on the control side. An
AEC3 delay that stays near zero while the far end plays means the reference is too late.

## The canceller (`canceller.rs`)

* `sonora::AudioProcessing` with only the echo canceller (AEC3 + its enforced 80 Hz high-pass),
  capture 48 kHz mono (stereo supported), render 48 kHz mono, frames of 480. AEC3 estimates the
  delay itself, so no `set_stream_delay_ms` is given.
* **Frame-aligned mode** (engine blocks are 480): frames are processed in place. **FIFO mode**
  for other sizes. An unexpected block that is not a multiple of 480 in aligned mode switches to
  the FIFO until the next `prepare` (the FIFO starts with the last processed frame, so 10 ms
  repeat once instead of a silent gap): every block keeps going through AEC3 with one constant
  delay, where the old raw pass-through jumped in time and let the echo through.
* **Latency:** AEC3's three-band filter bank and 64-sample block framing delay the voice by
  **432 frames (9 ms)**; the response is a short dispersive filter centred there (impulse peak at
  430–437, energy spread over a few samples). Declared through `latency_frames` so the chain's
  bypass warm-up and the latency readout are right.
* **States** published through atomics: `cancelling` (reference peak above −60 dBFS in the last
  second), `idle`, `no_reference` (loopback closed), `unsupported`. Without a reference AEC3 keeps
  running against silence: it removes nothing, and the voice does not jump by 9 ms whenever the
  loopback comes and goes (a delayed dry bypass would have been a different filter, i.e. a click).
* **Configuration:** AEC3 runs at a 48 kHz internal rate (`MaxProcessingRate::Rate48kHz`; sonora's
  32 kHz default band-limited the voice to 16 kHz) and uses the HMM transparent mode, which detects
  within a few seconds that there is no echo path (headphones) and stops suppressing the voice;
  the Legacy mode needed about 6–10 s of playback and muffled the voice until then ("underwater").
* **Strength** (`low` / `normal` / `high`) scales only the suppressor's normal-tuning ENR masks
  (×2 / ×1 / ×0.5). The near-end tuning, which protects the voice while the user talks, and
  `ep_strength.default_gain` stay at WebRTC's defaults at every level. A change builds a new instance on the control
  thread (32 ms), sends it through an SPSC queue and gets the old one back through a second
  queue; the control side bounds the in-flight count so the audio thread can always retire.
* **Real-time:** zero allocations *and* zero frees in `process` (counting allocator,
  `tests/realtime_alloc.rs`, including a strength swap). AEC3's comfort noise generator frees its
  start-up estimate after 1000 blocks (4 s); found with a backtrace in the allocator, it is moved
  off the audio thread by warming each instance for 4.2 s with −70 dBFS noise on the control
  thread. NaN/inf outputs are zeroed. Cost: ~80 µs per 10 ms frame (release), < 1 % of a core.
* `reset` clears this wrapper's FIFOs and re-primes the reference but keeps the adaptive filter.

## Chain position and presets

`echo_cancel` (processor id 39) is a fixed, switchable module **before the input gain**: the
adaptive filter models a linear echo path, so it must see the raw microphone; a gate, denoiser,
compressor or a gain change in front of it would break that model. The UI shows it as the first,
non-draggable tile with a switch.

| Preset | AEC | Why |
|---|---|---|
| Natural (default) | on, normal | everyday chat and calls |
| Gaming | on, normal | loud game audio; High is left to the user because it also ducks the voice more while both sides talk |
| Broadcast (`radio`) | on, normal | streaming voice |
| Warm | on, normal | chat character |
| Podcast | **off** | recording with closed headphones: nothing to cancel, cleanest path (no 9 ms, no extra high-pass) |

The module default is on, strength normal. Settings and user presets saved before this change
have no `echo_cancel.*` values; resolving them fills the defaults (registry `sanitize`), so old
presets load with AEC on and still match their baseline.

## Measured

Synthetic tests in `crates/echo-cancel/tests/echo.rs` (far end: speech-like noise with a syllabic
envelope; room: 50 ms delay, −8 dB direct path, 10 ms diffuse tail; −80 dBFS noise floor), release
build:

| Case | Result |
|---|---|
| Single talk, ERLE over the last 4 s | **41.0 dB** (output at the comfort-noise floor) |
| Loopback clock 100 ppm fast | **41.8 dB** |
| Each strength, single talk | 40.1 dB |
| Double talk, echo 7 dB below the voice (separate bands) | voice kept within **−0.9 dB**, echo band −45.9 dB |
| Double talk, echo 5 dB above the voice | voice ducked −5.2 / −7.4 / −8.7 dB (low / normal / high) |
| PC silent, voice through | −0.94 dB (high-pass + filter bank) |
| No reference stream | level within 1.5 dB, nothing removed |
| Voice delay through AEC3 | 430 frames by cross-correlation (declared 432) |

Verified live on a Windows 11 development PC (ignored tests, run by hand):

* `reference_capture_live` (`fs-audio-engine`): the loopback delivers 95 520 frames in 2 s, no gaps.
* `echo_reference_live` (`fs-core-service/tests`): a 440 Hz tone played by a process created
  through WMI (outside the test's process tree) is found in the reference, the ring drops nothing
  and the canceller switches to `cancelling`. No microphone is opened by this test.

## Not covered / open

* Echo from sources outside the PC (a TV, another device) cannot be cancelled: there is no
  reference for it.
* If playback latency is unusually short and the reference arrives after the echo, AEC3 cannot
  cancel it; `TARGET_FILL` was lowered to 15 ms for this, and `alignment()` exposes AEC3's delay
  estimate to check it. Still to measure on hardware with speakers (the delay estimate and the
  underrun count at 15 ms).
* A live end-to-end measurement with speakers (ERLE on the real room, in a call) is still to be
  recorded; headphones were in use, and the installed Koda FX was running, so the full app
  was not started from this branch.

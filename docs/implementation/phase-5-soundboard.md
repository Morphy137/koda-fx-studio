# Phase 5 — Soundboard (`crates/soundboard`)

**Status:** 5.1–5.5 done (2026-11-15). The roadmap text of 5.5 says the feedback warning was left
pending, and 5.6 (convolution reverb with the user's impulse responses) is still unchecked there;
**both were implemented on 2026-11-18** (`feature/ir-reverb`, commits `169ee49`, `68ff3b1`,
`794b6e1`; feedback detector `89f6dc7`) and are described below. Branch: `feature/soundboard`.

**Goal:** sounds on hotkeys, heard in Discord (through the virtual microphone) and in the
headphones, without ever touching the audio thread's real-time rules.

## Design

Decoding reads files, so it lives in its own crate (`fs-soundboard`); `fs-dsp` and `fs-voice-fx`
stay pure. Files are decoded **off the audio thread**; the audio thread only reads buffers that
were handed to it.

```mermaid
flowchart LR
    FILE["user file<br/>WAV/MP3/OGG/FLAC"] --> LOADER["loader thread<br/>decode + resample to 48 kHz"]
    LOADER --> LIB["Soundboard library<br/>(core-service)"]
    LIB -->|"Controller: SPSC commands"| PLAYER["Player (audio thread)<br/>16 voices"]
    PLAYER -->|"garbage queue"| LIB
    PLAYER --> POST["PostMixer on the capture thread<br/>voice + sounds, ducking, soft clip"]
    POST --> CABLE["cable ring"] & MON["monitor ring"]
```

## Key modules

| Module | Responsibility |
|---|---|
| `crates/soundboard/src/decode.rs` | `symphonia` (wav, pcm, mp3, ogg/vorbis, flac features only) → stereo `f32` at 48 kHz; source rates up to 192 kHz; tolerates up to 8 skipped packets |
| `crates/soundboard/src/resample.rs` | Offline conversion: upsampling by 4-point Catmull-Rom (same kernel as the drift resampler), downsampling after a Hann-windowed sinc low-pass so nothing above the new Nyquist aliases |
| `crates/soundboard/src/player/{mod,control,audio,playback}.rs` | `player()` returns a `Controller` (control thread) and a `Player` (audio thread) joined by a 256-entry command queue and a 512-entry garbage queue; playback state published through atomics (`PlaybackReader`) |
| `crates/audio-engine/src/post_chain.rs` | `PostMixer` and the `PostChainSource` trait: mixes the player after the voice chain on the capture thread |
| `crates/core-service/src/soundboard/*` | Library model, persistence (`soundboard.json`), background loader, waveform overview, mix settings |
| `crates/core-service/src/soundboard_audio.rs` | The player controller that outlives engine sessions and the adapter plugging it into the engine |
| `app/src-tauri/src/soundboard.rs` | Commands, `soundboard://library|sound|playback` events (playback pushed at 33 ms while playing), per-sound global shortcuts |
| `app/src/lib/screens/soundboard/` | Grid, drag-and-drop import (`file-drop.svelte.ts`), trim editor over the waveform overview |

## Player semantics

* Up to `MAX_SOUNDS = 128` sounds, `MAX_VOICES = 16` simultaneous, volume per sound up to ×4.
* Modes: **one-shot** (retrigger restarts), **loop** (wraps at the trim end), **toggle** (second
  press stops). A sound has at most one voice, so a retrigger never layers copies.
* Starts, stops and retriggers ramp over `FADE_FRAMES = 240` (5 ms); a retrigger fades out the old
  position, then restarts at the trim start.
* Buffers the audio thread lets go of travel back on the garbage queue and are dropped by the
  controller: the player never allocates **or frees**.

## Mixing (5.2, 5.3, 5.5)

The engine's internal buffers and both outputs became **stereo** in this phase (the voice chain
stays mono). The mix runs on the capture thread in the same callback as the voice, so:

* the voice gets no extra latency;
* the sounds share the voice's drift compensation on both outputs (no separate clock to manage).

Per destination: voice and sounds have separate volumes for the cable and the monitor (the voice
monitor volume is applied before the ring). **Ducking** lowers the voice while a sound plays
(default 12 dB, attack 20 ms, release 400 ms, depth up to 40 dB). A latency-free soft clip above
0.8 protects the sum.

## Library and limits

* `soundboard.json` stores **paths** to the user's files (not copies), with schema version,
  per-sound settings (name, volume, mode, trim start/end, colour, shortcut) and the mix settings.
  Loading never fails on content: bad fields take defaults, entries without a path are skipped,
  an unusable document is set aside as `.bak`.
* Initial limits were 60 s per sound and 256 MiB total. On 2026-11-15 long sounds were added:
  sounds up to 60 s stay in memory; longer ones (up to **15 min**) are decoded when triggered and
  released after **10 min** unused (`LONG_SOUND_IDLE_RELEASE`); total budget **1 GiB**; input files
  up to 512 MiB.
* Sounds load whether or not the engine runs but play only while it runs
  (`audio.not_running` otherwise).

## 5.5 Feedback warning (added 2026-11-18)

Two layers in `crates/audio-engine`:

* **Static risk** (`output_risk.rs`): a monitor output whose form factor is speakers or line level
  is flagged; headphones and unknown devices are not (a wrong warning is worse than none). The UI
  also flags a monitor on the microphone's own USB device (`usb_key`).
* **Live detection** (`feedback.rs`, `feedback_watch.rs`): the capture thread publishes raw samples
  into a lock-free tap (relaxed atomic stores) only while monitoring; a plain watcher thread runs
  4096-point frames (hop 2048) in 150 Hz–8 kHz and raises the warning only when a single dominant
  peak (tonality ≥ 0.85, above −55 dB) keeps its frequency (±3 bins) and rises ≥ 9 dB over at least
  14 frames, confirmed 3 times. Speech (broadband), sung notes (harmonics, drift) and whistles
  (steady level) do not trigger it.

## 5.6 Convolution reverb with the user's impulse responses (added 2026-11-18)

* **DSP** (`crates/voice-fx/src/effects/ir_reverb/`): mono IR (≤ 6 s, 288 000 frames), each channel
  convolved with a **non-uniform partitioned convolution**: the first 128 taps directly in the time
  domain, the rest in three overlap-save FFT stages with blocks of 128, 1024 and 4096 frames and a
  frequency-domain delay line. Each stage starts at least one of its own blocks into the response,
  so its output is ready in time and the effect adds **zero latency**. Kernels (normalisation,
  length cap, FFT partitions with `realfft`) are built off the audio thread and handed over whole;
  switching IRs crossfades over 60 ms.
* **Library** (`crates/core-service/src/impulse_response.rs`): the app ships no IRs. Importing
  decodes the file with the soundboard decoder, downmixes to mono, trims silence at both ends,
  checks that a kernel can be built, assigns an id and keeps a **copy** under
  `impulse-responses\` so presets and characters can reference it by id (`fx_ir_reverb.ir`). The
  first version had four fixed slots; on 2026-11-19 it became an unlimited dynamic library
  (`ParamTarget::DynamicChoice`, index v2).

## Testing

* `crates/soundboard/tests/`: `decode.rs` (committed tiny fixtures per format, exact copy at
  48 kHz, mono duplication, up/downsampling with alias rejection, limits), `player.rs`
  (modes, retrigger, fades, limits), `realtime_alloc.rs` (no allocation or free on the audio path).
* `crates/audio-engine/tests/post_mix.rs`, `post_mix_alloc.rs`; `feedback_tests.rs`.
* `crates/core-service/src/soundboard/library_tests.rs`, `library_long_tests.rs` (lazy loading and
  idle release with a fake clock), `service/soundboard_api_tests.rs`.
* `crates/voice-fx/tests/ir_reverb_realtime_alloc.rs` and `effects/ir_reverb/tests.rs`.

## Known limitations

* No crossfade at the loop point.
* An MP3/OGG/FLAC truncated exactly at a packet boundary loads as a shorter file.
* At the end of the phase nobody had heard the sounds in Discord or in the headphones; the real
  window (file dialog, drag and drop, shortcuts) was tested later by the owner. Measuring the
  start-up time of a long real MP3 was left open.

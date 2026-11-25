# Koda FX — Architecture

Koda FX is a Windows desktop application that captures **any microphone**, runs it through a
real-time voice chain (cleanup, dynamics, creative effects, soundboard mix) and plays the result
into a virtual microphone (VB-Cable) and, optionally, into the user's headphones. The Fifine K688
is the reference microphone and has an optional known-model profile; it is never required.

This document describes how the system is put together today. For how each part was built,
phase by phase, see [`docs/implementation/README.md`](implementation/README.md). Decisions and
measurements live in their own documents and are linked rather than repeated:

| Document | Contents |
|---|---|
| [`proposal.md`](proposal.md) | Original scope and goals (Spanish) |
| [`roadmap.md`](roadmap.md) | Phases, task checkboxes and the session log (Spanish) |
| [`adr/0001-stack-rust-tauri.md`](adr/0001-stack-rust-tauri.md) | Why Rust + Tauri 2 + SvelteKit |
| [`adr/0002-virtual-device-vb-cable.md`](adr/0002-virtual-device-vb-cable.md) | Why VB-Cable, never a self-signed driver |
| [`adr/0003-echo-cancellation-aec3.md`](adr/0003-echo-cancellation-aec3.md) | Why WebRTC AEC3 through `sonora`, with a process-loopback reference |
| [`research/phase-0.md`](research/phase-0.md) | WASAPI periods, latency, VB-Cable delay, Discord capture tests |
| [`protocol-k688.md`](protocol-k688.md) | USB/UAC/HID descriptors of the K688 |
| [`research/`](research/) | Per-phase measurements (pitch, vocoder, routing, DeepFilterNet, RVC, ONNX) |
| [`installer.md`](installer.md) | NSIS installer and the branded "Koda FX Setup" |
| [`shortcuts.md`](shortcuts.md) | Global shortcut catalogue |

---

## 1. System overview

```mermaid
flowchart LR
    MIC["Microphone<br/>(any capture endpoint)"] -->|"WASAPI shared"| ENGINE
    subgraph APP["koda-fx.exe"]
        UI["SvelteKit UI<br/>(WebView2)"] <-->|"Tauri commands / events"| SHELL["Tauri shell<br/>app/src-tauri"]
        SHELL <--> CORE["fs-core-service<br/>AudioService"]
        CORE <-->|"atomics, SPSC queues"| ENGINE["fs-audio-engine<br/>real-time threads"]
        CORE --> ROUTING["fs-routing<br/>sessions, per-app routes"]
        CORE --> MICDEV["fs-mic-device<br/>endpoint volume/mute"]
        CORE --> SETUP["fs-system-setup<br/>VB-Cable checks"]
    end
    ENGINE -->|"WASAPI exclusive<br/>24-bit, 48 kHz, stereo"| CABLE["CABLE Input<br/>(VB-Cable)"]
    CABLE --> APPS["Discord / OBS / games<br/>read CABLE Output"]
    ENGINE -->|"WASAPI shared"| PHONES["Monitor output<br/>(headphones)"]
```

* **One process.** UI, control logic and the audio engine all run inside `koda-fx.exe`. There is
  no service, no driver and no injection into other processes. The only system dependency is the
  signed VB-Cable driver ([ADR 0002](adr/0002-virtual-device-vb-cable.md)).
* **Single instance.** `tauri-plugin-single-instance` forwards a second launch to the running
  one (two instances would fight over the exclusive cable stream). The same channel carries
  `--quit`, used by the setup to close the app gracefully.
* **Local only.** No telemetry and no network access at run time; the diagnostic report is text
  the user copies by hand.

### Repository layout

| Path | Kind | Responsibility |
|---|---|---|
| `crates/dsp` (`fs-dsp`) | lib, pure DSP | `Processor` contract, `ProcessorChain`, parameters, smoothing, biquads, EQ, gate, compressor, de-esser, saturation + 2× oversampling, limiter, RNNoise wrapper, meters, BS.1770 loudness |
| `crates/voice-fx` (`fs-voice-fx`) | lib, pure DSP | The 25 voice effects: pitch/formant (YIN + TD-PSOLA), auto-tune, vocoder, harmonizer, FDN and convolution reverbs, radio, ring modulator, bitcrusher and 16 more |
| `crates/denoise-hq` (`fs-denoise-hq`) | lib | DeepFilterNet 3 on a worker thread, and the `DenoiseSelector` that switches between it and RNNoise |
| `crates/echo-cancel` (`fs-echo-cancel`) | lib, pure DSP | Acoustic echo cancellation: WebRTC AEC3 (`sonora`) behind the `Processor` contract, the far-end reference ring and its drift-compensating aligner |
| `crates/soundboard` (`fs-soundboard`) | lib, I/O | File decoding (`symphonia`), offline resampling, real-time polyphonic player |
| `crates/audio-engine` (`fs-audio-engine`) | lib, WASAPI | Device enumeration, hot-plug, the three real-time threads, drift compensation, supervisor; the echo reference thread (process loopback) |
| `crates/mic-device` (`fs-mic-device`) | lib, Win32 | Capture level and mute of the active microphone (`IAudioEndpointVolume`); `k688` module reserved for model-specific features |
| `crates/routing` (`fs-routing`) | lib, Win32 | Audio session list, icons, per-app output routing (undocumented policy API), "Listen to this device", process list, mic USB info |
| `crates/system-setup` (`fs-system-setup`) | lib, Win32 | VB-Cable detection, driver-pack discovery/extraction/signature check, elevated install, restart detection |
| `crates/core-service` (`fs-core-service`) | lib | `AudioService`: the only API the Tauri layer talks to; settings, presets, characters, soundboard library, Stream Safe policy, first run, app profiles, diagnostics |
| `app/src-tauri` (`koda-fx`) | bin | Tauri 2 shell: commands, event publishers, tray, window, global shortcuts, logging, autostart |
| `app/src` | SvelteKit 5 / TS | UI, design system (`lib/ui`), i18n (`lib/i18n`), development mock backend |
| `tools/setup` (`koda-fx-setup`) | bin | Branded installer that embeds and drives the NSIS installer |
| `tools/hid-monitor`, `tools/latency-probe`, `tools/loopback-probe` | bin | Phase 0 research tools (read-only HID monitor, WASAPI latency probe, per-process loopback probe) |

### Crate dependency graph

```mermaid
flowchart TD
    DSP["fs-dsp<br/>(nnnoiseless, rtrb)"]
    VFX["fs-voice-fx<br/>(realfft)"] --> DSP
    DHQ["fs-denoise-hq<br/>(deep-filter-rt / tract)"] --> DSP
    AEC["fs-echo-cancel<br/>(sonora AEC3, rtrb)"] --> DSP
    ENG["fs-audio-engine<br/>(windows, realfft)"] --> DSP
    SB["fs-soundboard<br/>(symphonia)"]
    MIC["fs-mic-device<br/>(windows)"]
    RT["fs-routing<br/>(windows)"]
    SYS["fs-system-setup<br/>(windows)"]
    CORE["fs-core-service"] --> ENG & DSP & VFX & DHQ & AEC & SB & MIC & RT & SYS
    APP["koda-fx (app/src-tauri)"] --> CORE
    SETUPBIN["koda-fx-setup (tools/setup)"]
```

Rules enforced by this shape (from [`AGENTS.md`](../AGENTS.md)):

* `fs-dsp` and `fs-voice-fx` are pure DSP: no I/O, no OS calls, unit-tested module by module.
* Anything that does I/O has its own crate (`fs-soundboard` decodes files; `fs-denoise-hq`
  carries a heavy model dependency and a worker thread so `fs-dsp` stays free of it).
* All `unsafe` WASAPI/COM code of the engine lives in its private `sys` module.
* `fs-core-service` is the only crate the Tauri layer uses; `koda-fx-setup` shares no Rust code
  with the app (it shares the UI design system and dictionaries at the frontend level).

---

## 2. Process and thread model

```mermaid
flowchart TB
    subgraph UI_T["UI thread (Tauri event loop)"]
        W["window, tray and<br/>global-shortcut callbacks"]
    end
    OFF["offload worker<br/>(single, ordered)"]
    CMD["Tauri async command workers"]
    LOCK[("Mutex&lt;AudioService&gt;")]
    PUB["publishers:<br/>audio (33 ms / 500 ms), soundboard,<br/>stream safe (40 ms / 2 s), mic hardware (150 ms),<br/>app-profile watcher (1.5 s)"]
    SUP["engine supervisor<br/>(non real time)"]
    FW["feedback watcher"]
    CAP["capture + processing<br/>MMCSS Pro Audio"]
    CAB["cable render<br/>MMCSS Pro Audio"]
    MON["monitor render<br/>MMCSS Pro Audio"]
    DFN["DeepFilterNet worker<br/>MMCSS Pro Audio"]
    REF["echo reference<br/>(process loopback)<br/>MMCSS Pro Audio"]
    LDR["soundboard decoder"]
    RW["routing / session / mic-device<br/>COM workers"]

    W -->|"never waits on the lock"| OFF
    OFF --> LOCK
    CMD --> LOCK
    PUB --> LOCK
    LOCK -->|"start/stop, params"| SUP
    SUP -->|"spawn / join"| CAP & CAB & MON
    CAP -->|"rtrb ring"| CAB
    CAP -->|"rtrb ring"| MON
    CAP <-->|"SPSC frames"| DFN
    REF -->|"SPSC ring"| CAP
    CAP -.->|"atomic tap"| FW
    LDR -->|"SPSC commands"| CAP
```

| Thread | Real time | Owner | What it does |
|---|---|---|---|
| UI thread | no | Tauri | Window, tray and global-shortcut callbacks. Anything that needs the service lock is pushed to the offload worker (`app/src-tauri/src/offload.rs`), because the lock can be held for seconds while the engine opens devices; waiting for it on the UI thread froze the window ("Not responding", fixed in 9.1b). |
| Command workers | no | Tauri | `#[tauri::command]` handlers (108 commands). Long ones are `async` so they never run on the UI thread. |
| Publishers | no | `app/src-tauri` | Poll the service and emit events: `audio://snapshot` every 33 ms while running (500 ms stopped), `audio://visual` while the visualiser is on, `soundboard://playback` while something plays, `stream-safe://snapshot` every 40 ms while the mixer is visible (2 s otherwise), mic hardware every 150 ms, tray sync every 400 ms. |
| App-profile watcher | no | `app/src-tauri/src/app_profiles.rs` | Every 1.5 s, only while the feature is on: reads the process list and the foreground window without the service lock, then applies the pure decision from `core-service`. |
| Engine supervisor | no | `fs-audio-engine` | Owns the audio session: resolves devices, spawns and joins the real-time threads, reacts to failures and device notifications, publishes status and events. |
| Capture | **yes** | `fs-audio-engine` | Reads the microphone, runs the whole voice chain and the post-chain soundboard mix, writes stereo frames to the output rings. |
| Cable render | **yes** | `fs-audio-engine` | Drift-compensated read from its ring, converts to 24-bit packed PCM, writes `CABLE Input` (exclusive). |
| Monitor render | **yes** | `fs-audio-engine` | Same for the monitor device (shared mode); only open while voice or soundboard monitoring is on. |
| DeepFilterNet worker | worker (MMCSS) | `fs-denoise-hq` | Runs DFN3 inference on 10 ms frames; idle (sleeping) unless "High quality" denoise is selected. |
| Echo reference | I/O (MMCSS) | `fs-audio-engine` (`reference.rs`) | Process loopback of everything the PC plays except Koda FX's own process tree; pushes 48 kHz mono into the echo canceller's ring, fills QPC clock gaps with silence, retries with backoff. Started and joined with each engine session by `core-service`. |
| Feedback watcher | no | `fs-audio-engine` | Drains a lock-free tap of the capture signal every 25 ms and runs the acoustic-feedback detector. |
| Soundboard loader | no | `fs-core-service` | Decodes sound files into player buffers. |
| COM workers | no | `fs-routing`, `fs-mic-device` | Own their COM apartment; calls carry a 3 s timeout, after which the feature reports "unsupported" instead of hanging the app. |

There is no separate AI inference thread beyond the DeepFilterNet worker: the RVC voice
conversion and the ONNX Runtime layer were prototyped and dropped in Phase 8 (see
[`implementation/phase-8-ai-denoise-and-effects.md`](implementation/phase-8-ai-denoise-and-effects.md)).

### Real-time thread setup

Every real-time thread (`crates/audio-engine/src/threads/mod.rs`):

1. registers with MMCSS task **"Pro Audio"** (`AvSetMmThreadCharacteristicsW`),
2. initialises COM in the MTA,
3. flushes denormals by setting FTZ and DAZ in MXCSR (`0x8040`, `sys/com.rs`),
4. opens its own stream (COM interfaces are apartment-bound), reports success or failure,
5. waits at a start gate opened by the supervisor, then runs its event-driven loop until its stop
   flag is set (`EVENT_WAIT_TIMEOUT_MS = 100`).

### Real-time rules

Enforced by convention, code review and tests (see §13):

* **No allocation** on the audio path. Buffers are sized in `Processor::prepare`; anything
  removed on the audio thread (chain processors, soundboard buffers) travels back on a
  "garbage" SPSC queue and is dropped by the control side.
* **No locks**, no waiting: control → audio uses `rtrb` SPSC queues and relaxed atomics
  (`fs_dsp::param`); audio → control uses atomics (meters, counters, flags).
* **No logging and no blocking I/O**: glitch counters (underruns, discontinuities) are atomics
  read by the control side and logged at most every 30 s.
* **No panics**: inputs are clamped, NaN/inf sanitised, indices bounded. In release builds
  `panic = "abort"`, so a panic would end the process; the panic hook logs it synchronously first.
* **Denormals flushed** in hardware (MXCSR) plus explicit floors in recursive filters.

---

## 3. Audio signal path

```mermaid
flowchart LR
    M["Mic packet<br/>(shared, 10 ms)"] --> MONO["mono extraction<br/>(profile: ch 0; else average)"]
    MONO --> HM["hardware-mute<br/>detection"]
    HM --> AE["echo cancel<br/>AEC3"] --> IG["input gain"] --> IT["input tap"]
    LB["echo reference<br/>(loopback, minus Koda FX)"] -->|"SPSC ring"| AE
    subgraph R["reorderable (user order)"]
        DN["denoise<br/>RNNoise | DFN3"] --> GT["gate"] --> EQ["8-band EQ"] --> CP["compressor"] --> DS["de-esser"] --> ST["saturation 2x OS"]
    end
    IT --> DN
    ST --> FX["voice-FX block<br/>25 effects, fixed order"]
    FX --> LIM["limiter<br/>-1 dBFS look-ahead"]
    LIM --> OG["output gain"] --> MS["software mute"] --> LT["loudness tap"] --> OT["output tap"]
    OT --> MG["hardware-mute gate<br/>(profile only)"]
    MG --> PM["post-chain mix<br/>voice + soundboard<br/>(ducking, soft clip)"]
    SB["soundboard player<br/>16 voices"] --> PM
    PM -->|"ring + drift"| CAB["CABLE Input<br/>exclusive 24-bit<br/>(shared fallback)"]
    PM -->|"ring + drift<br/>(monitor gains)"| MON["monitor<br/>shared"]
```

* **Format.** The engine works at **48 kHz in `f32`**. The voice chain is **mono**; after it the
  signal is stereo, so the soundboard and the outputs share one stereo transport.
* **Capture** (`threads/capture.rs`, `pipeline.rs`): shared mode, event driven. The measured
  shared-mode period is fixed at 480 frames (10 ms) on every device of the reference machine
  ([phase-0](research/phase-0.md)), which is also RNNoise's frame. A microphone with a
  `MicProfile` that is "mono presented as multichannel" (the K688) uses channel 0; any other
  multichannel microphone is averaged.
* **Voice chain** (`crates/core-service/src/chain.rs`, `modules.rs`, `chain_order.rs`): one
  `fs_dsp::chain::ProcessorChain` (up to `MAX_CHAIN_SLOTS = 64`) whose slots are
  `echo_cancel, input_gain, input_tap, [denoise, gate, eq, compressor, deesser, saturation] (any order),
  fx block, limiter, output_gain, mute stage, loudness tap, output tap`. The limiter is one of
  the seven reorderable modules; the 25-effect FX block is always inserted immediately before
  it. Every module is always inserted; "enabled" only clears the chain's bypass flag.
* **Echo cancellation** (`crates/echo-cancel`, [ADR 0003](adr/0003-echo-cancellation-aec3.md),
  [implementation note](implementation/echo-cancellation.md)): fixed first slot, before the
  input gain, because AEC3's adaptive filter needs the raw, linear microphone signal. Its
  reference is read from a lock-free ring through a PI-steered fractional aligner (target fill
  20 ms). Without a reference it keeps running against silence and removes nothing.
* **Post-chain mix** (`post_chain.rs`): voice plus the soundboard source on the capture thread,
  in the same callback, so the voice gets no extra latency and both share one drift loop.
  Optional ducking (default depth 12 dB, attack 20 ms, release 400 ms) and a latency-free soft
  clip above `SAFETY_KNEE = 0.8` on the sum.
* **Hardware-mute gate** (`mute_gate.rs`, only with a profile that mutes to digital silence):
  while the device is muted, the processed voice ramps to silence over 10 ms right after the
  chain and the chain is reset once, so reverb/delay tails or the denoiser state never leak out
  after an unmute. A setting ("soundboard while muted") also silences the soundboard.
* **Outputs**: two lock-free rings (`RING_CAPACITY_FRAMES = 16384`) feed the cable and monitor
  threads, each with its own drift compensator (§3.2).

### 3.1 Output stream modes

| Output | Mode | Format | Why |
|---|---|---|---|
| Microphone | shared | device mix format, converted to `f32` | The mic must stay usable by other apps. |
| `CABLE Input` | **exclusive**, event driven, device minimum period (2 ms measured) | 24-bit packed PCM, then 16-bit PCM, stereo, 48 kHz (`EXCLUSIVE_CANDIDATES`) | A shared stream to the cable is captured by Discord's full-screen share and duplicates the voice; an exclusive stream is not, and the cable's own delay drops from ~60–90 ms to ~36 ms ([phase-0](research/phase-0.md)). |
| `CABLE Input` fallback | shared | mix format | When exclusive fails (`AUDCLNT_E_DEVICE_IN_USE`, format rejected, exclusive control disabled in Windows). The status carries the failure `HRESULT`, the UI shows a warning, and the supervisor retries exclusive every 10 s (`EXCLUSIVE_RETRY_PERIOD`). |
| Monitor | shared, never exclusive | mix format | The headphones must stay usable by other apps. |

Opening the cable in exclusive mode makes Koda FX its only writer: other apps playing into
`CABLE Input` lose their stream. Readers of `CABLE Output` are unaffected.

### 3.2 Clock-drift compensation

Capture, cable and monitor run on three independent device clocks. Each output ring is read
through `drift::compensator` (`crates/audio-engine/src/drift/`):

* **Resampler:** 4-point, 3rd-order Hermite (Catmull-Rom) fractional interpolation over stereo
  frames with one shared phase (channels cannot drift apart). For history `y[-1..2]` and
  fraction `t`:
  `y(t) = y0 + t/2·(y1 − y−1) + t²·(y−1 − 5/2·y0 + 2·y1 − 1/2·y2) + t³/2·(3·(y0 − y1) + y2 − y−1)`.
* **Controller:** a PI loop on the low-pass-filtered ring fill (time constant 0.25 s) steers the
  ratio `r = 1 + kp·e + ki·∫e`, clamped to ±0.5 % with integral anti-windup. Designed as a
  critically damped second-order loop (`ωn = 0.5 rad/s`, `ζ = 1`): the plant is an integrator
  (`fill' = −fs·(r − 1)`), so `kp = 2ζωn/fs` and `ki = ωn²/fs`.
* **Targets** (`drift/policy.rs`): target fill = one capture period + margin (2 ms for the
  cable, 5 ms for the monitor, which pulls whole periods); priming starts at target + half the
  burst swing; above 4× target the ring is resynchronised instead of adding permanent latency.

### 3.3 Latency budget

Measured in Phase 0 and Phase 1 (details in [`research/phase-0.md`](research/phase-0.md)):

| Segment | Value |
|---|---|
| Mic → `CABLE Input`, empty chain | ~21 ms (24 ms observed in the Phase 1 check) |
| VB-Cable internal (`CABLE Input` → `CABLE Output`), exclusive | ~36 ms |
| RNNoise (frame-aligned) | 10 ms |
| DeepFilterNet 3 ("High quality") | 50 ms (instead of RNNoise's 10 ms) |
| Echo cancellation (AEC3 filter bank) | 9 ms (432 frames) when on |
| Limiter look-ahead (default) | 2.5 ms |
| Saturation 2× oversampling | 31 frames (~0.65 ms) |
| Pitch/formant shifter, auto-tune, harmonizer (PSOLA) | 40 ms each when active |

The chain publishes its total declared latency (`Processor::latency_frames` of non-bypassed
slots) every block, because a denoise engine switch changes it without any insert/remove.

---

## 4. Real-time building blocks

### 4.1 The `Processor` contract (`crates/dsp/src/processor.rs`)

```rust
pub trait Processor: Send {
    fn prepare(&mut self, spec: &ProcessSpec);      // allocate here (sample rate, max block, channels)
    fn process(&mut self, buffer: &mut AudioBuffer); // real time: no alloc/lock/log/panic
    fn reset(&mut self);                             // clear state, no allocation
    fn latency_frames(&self) -> usize { 0 }          // declared, summed by the chain
}
```

`AudioBuffer` holds up to `MAX_CHANNELS = 2` channels with a fixed capacity.

### 4.2 `ProcessorChain` (`crates/dsp/src/chain.rs`)

`ProcessorChain::new` returns the audio-side chain and a `ChainController`. The controller sends
`Insert`, `Remove`, `Move`, `SetBypass` and `ResetAll` over a 128-entry SPSC queue; the chain
applies them at the start of its next `process`. Removed processors come back over a 256-entry
garbage queue. Bypass is a 10 ms dry/wet crossfade. When a processor with latency is enabled
from a reset state, the slot keeps playing the dry signal while it feeds the processor for its
declared latency (warm-up), and only then crossfades; delaying the dry signal instead produced a
cut to silence and a jump (see
[phase 4](implementation/phase-4-voice-fx.md)).

### 4.3 Parameters

* `fs_dsp::param` provides `FloatParam`/`BoolParam` style atomics with relaxed ordering; DSP
  modules read them once per block or per control interval and ramp changes
  (`fs_dsp::smoothing`, typically 20 ms).
* `fs-core-service/src/params.rs` + `registry.rs` build one table of every controllable value:
  a `ParamDescriptor` (id such as `compressor.threshold_db`, kind, range, default, unit, options)
  paired with a `ParamTarget` (the DSP handle or a module's bypass flag). Ranges and defaults are
  read from the DSP handles themselves; the registry is derived once from a throw-away assembly
  of the modules, so presets, files and the UI can never disagree with the DSP.

---

## 5. Parameter and state flow (UI ↔ core-service)

```mermaid
sequenceDiagram
    participant UI as Svelte UI
    participant T as Tauri command
    participant S as AudioService (mutex)
    participant A as Audio thread
    participant P as Publisher thread
    UI->>T: invoke("set_param", {id, value})
    T->>S: lock, validate via registry
    S->>A: atomic store / SPSC command
    S-->>T: Ok
    S->>S: mark settings dirty (autosave)
    A-->>P: meters, counters (atomics)
    P->>S: snapshot()
    P-->>UI: emit audio://snapshot (~30 Hz)
    Note over P,UI: audio://params is emitted only when values changed<br/>by something other than the UI (shortcut, preset, profile)
```

* **Commands** (`app/src-tauri/src/*.rs`): thin wrappers that lock `Mutex<AudioService>`, call one
  method and map `fs_core_service::Error` (stable string codes such as
  `audio.not_running`) to the UI. File dialogs run on the Rust side outside the lock.
* **Events**: `audio://snapshot`, `audio://event`, `audio://params`, `audio://visual`,
  `soundboard://library|sound|playback`, `stream-safe://snapshot|routing-changed`,
  `mic-hardware://changed`, `shortcuts://changed`, `app-profiles://status`, `app://notice`.
* **Meters**: processors publish to lock-free handles (`fs_dsp::meter`, `loudness`); the
  publisher reads them with a few relaxed loads (`core-service/src/meters.rs`).
* **Visualiser**: tap processors copy the input and output blocks into SPSC rings only while
  the visualiser is enabled (otherwise `process` returns immediately). The publisher computes a
  2048-point FFT (`realfft`, hop 1024) into 48 log-spaced bands from 40 Hz to 20 kHz with
  30 ms attack / 300 ms decay ballistics, plus a 100 bucket/s waveform envelope
  (`core-service/src/visual.rs`).
* **Frontend stores** (`app/src/lib/audio/*.svelte.ts`) subscribe to these events with Svelte 5
  runes. `lib/audio/backend.ts` picks the Tauri backend inside the app, a mock backend in
  `npm run dev` (development only, tree-shaken from builds) and a "no backend" stub otherwise.

---

## 6. Persistence

All user data lives in `%APPDATA%\KodaFX` (moved automatically from the legacy
`%APPDATA%\FifineStudio`). Logs go to `%LOCALAPPDATA%\KodaFX\logs`.

| File / folder | Owner module | Format |
|---|---|---|
| `settings.json` | `core-service/src/storage/settings_file.rs` | `{schema_version: 1, audio, chain_order, behavior, ui, last_session, ...}`; tolerant parsing (unknown fields ignored, wrong types defaulted, values sanitised by the registry); unreadable files are quarantined as `.bak`. |
| `presets\*.fspreset` | `storage/user_presets.rs`, `preset_file.rs` | `{format: "fspreset", version: 1, name, created_at, values, chain_order}`; ids `user:<slug>`; untrusted on import (size ≤ 64 KiB, depth ≤ 6, ids filtered, floats clamped, order repaired). |
| `presets\factory\*.fspreset`, `hidden.json` | `storage/factory_presets.rs` | User overrides and deletions of built-in presets; a damaged override falls back to the built-in. |
| `characters\*.fscharacter`, `characters\factory\` | `storage/user_characters.rs`, `factory_characters.rs` | Voice characters: only `fx_*` parameters. |
| `soundboard.json` | `core-service/src/soundboard/persistence.rs` | `{schema_version: 1, next_id, mix, sounds}`; stores **paths** to the user's files, not copies. |
| `impulse-responses\` + `index.json` | `core-service/src/impulse_response.rs` | **Copies** of the user's impulse responses, referenced by id from presets and characters. |
| `setup-handoff.json` | `app/src-tauri/src/installer_handoff.rs` | Written by the setup, consumed (deleted) on the next launch. |

* **Writes are atomic** (write to a temp file, then replace; `storage/atomic_file.rs`) and never
  happen on an audio thread or under the service lock (`PendingSave`).
* **Autosave** (`autosave.rs`): a change marks the settings dirty; they are written after 1 s
  without changes, and at most 10 s after the first unsaved change.
* **Backend-owned keys inside the UI preferences**: first-run progress (`first_run`) and app
  profile rules (`app_profiles`) are stored in the preferences object under keys the backend
  owns, so a save from the frontend never overwrites them.
* **Never persisted on purpose:** software mute, monitoring on/off and stream mode (all start
  off). `last_session` stores window geometry (discarded if off-screen) and whether the engine
  was on according to the user's last action.

---

## 7. Device handling

* **Enumeration** (`audio-engine/src/device_scan.rs`, `sys/endpoint.rs`): `IMMDeviceEnumerator`,
  read-only. Each `DeviceInfo` carries flow, kind (`Microphone`, `VirtualCable`, `Other`), USB
  key, `MicProfile` and the monitor feedback risk (speakers/line out are flagged; headphones and
  unknown form factors are not).
* **Automatic choices** (`plan.rs`): capture = saved device id, else the Windows default capture
  endpoint (never `CABLE Output`); cable = the stereo `CABLE Input` (not `CABLE In 16ch`);
  monitor = saved id, else the default render endpoint unless it is the cable. A saved id waits
  for exactly that device; an automatic choice follows the Windows default wherever it moves.
* **`MicProfile`** (`audio-engine/src/devices.rs`): detected from the USB `VID/PID` in the
  endpoint hardware id (`vid_3142&pid_0068` → `FifineK688`); the friendly name is used only
  when Windows reports no hardware id. The profile enables two quirks and nothing else:
  channel 0 instead of a downmix, and hardware-mute detection by digital silence (≥ 100 ms of
  exact zeros mutes, ≥ 10 ms of signal unmutes; `silence.rs`). No other microphone is affected.
* **Hot-plug** (`sys/notify.rs`): an `IMMNotificationClient` only sends a wake-up on a channel.
  The supervisor debounces bursts (250 ms quiet, 1 s max), re-plans from a fresh device list and
  restarts only what changed.
* **Recovery**:
  * *Inside the engine* (`supervisor/machine.rs`, a pure state machine fed with timestamps):
    the voice path (capture + cable) retries with exponential backoff 0.5 s → 5 s; the monitor
    path restarts independently and can never stop the voice; the cable retries exclusive mode
    every 10 s while in the shared fallback.
  * *Around the engine* (`core-service/src/recovery.rs`): if the supervisor thread dies or the
    processor is lost (`EngineState::Failed`), `AudioService::supervise_engine` rebuilds the
    whole engine with a new chain, backoff 1 s → 30 s, reset after 60 s of stable running. The
    title bar shows `engine_recovering`.
* **Microphone hardware** (`crates/mic-device`): the generic level and mute of the active capture
  endpoint through `IAudioEndpointVolume`, on a COM worker with a 3 s timeout, with change
  notifications; it rebinds when the engine's capture device changes and reports
  "unsupported" for endpoints without a volume control. The K688 HID channels are never written
  (and Phase 0 showed its controls send no HID reports at all; see
  [`protocol-k688.md`](protocol-k688.md)).
* **Acoustic feedback warning** (`feedback.rs`): on the watcher thread, 4096-point frames with
  2048 hop between 150 Hz and 8 kHz; a warning needs a dominant narrow peak (tonality ≥ 0.85)
  that holds its frequency (±3 bins) and rises ≥ 9 dB over ≥ 14 frames, confirmed 3 times.

---

## 8. Stream Safe and routing

The goal: sharing the full screen on Discord with audio must never send friends their own voices
or the user's voice twice.

| Risk | Design answer |
|---|---|
| Discord captures what the app plays into the cable | Cable written in **exclusive** mode (§3.1); measured invisible to per-process loopback and to Discord's full-screen share. |
| Monitor in the headphones is captured by the share | **Stream mode** (manual: title-bar button, tray, global shortcut) mutes voice and soundboard monitoring. No documented local API tells when Discord is streaming, so it is not automatic. |
| Discord or another call app plays into a virtual device | Session audit + findings. |
| An app routed to `CABLE Input` | Per-app routing finding `app_routed_virtual`. |
| Windows "Listen to this device" on the mic or `CABLE Output` | Read-only check of an undocumented property store value (`crates/routing/src/listen.rs`); the fix opens the Recording tab. |

* **Sessions** (`crates/routing/src/windows_backend.rs`): `IAudioSessionManager2` on every
  render endpoint, with icons, names and live peak levels; refreshed on notifications.
* **Per-app routing** (`crates/routing/src/policy.rs`, `windows_policy.rs`): the undocumented
  `Windows.Media.Internal.AudioPolicyConfig` activation factory (layout from EarTrumpet, MIT),
  IID chosen by Windows build, called on its own thread behind the `AppRoutePolicy` trait with a
  3 s timeout. Any failure switches the feature to "unsupported" with manual steps
  (`ms-settings:apps-volume`). Full write-up: [`research/phase-6-routing.md`](research/phase-6-routing.md).
* **Policy** (`core-service/src/stream_safe.rs`, `routing_service.rs`, `listen.rs`,
  `communications.rs`): pure functions from observations to findings (info, warning, problem),
  shown on the Stream Safe screen and summarised in a single title-bar alert.

Deferred: the "Stream mix" for OBS (6.5), which needs a second virtual cable. Per-process
loopback capture (6.1) is now used, in exclude mode, for the echo canceller's reference (§3).

---

## 9. AI and heavy DSP

* **DeepFilterNet 3** (`crates/denoise-hq`, crate `deep-filter-rt` with `tract`, model embedded,
  CPU only). `tract` allocates during inference, so DFN3 never runs in the audio callback: the
  capture thread cuts 10 ms frames into an SPSC ring, the worker answers, and results are played
  2 hops later (20 ms transport + 30 ms model = 50 ms declared latency, dry path delayed to
  match). Late results are replaced by the dry signal for that frame and discarded on arrival;
  frames carry a generation tag so a reset invalidates frames in flight. `DenoiseSelector`
  warms the incoming engine on the live signal and cross-fades over 30 ms; the model loads in
  the background on first use. Measured ~2 % of one core
  ([`research/phase-8-deepfilter.md`](research/phase-8-deepfilter.md)).
* **ONNX Runtime + DirectML and RVC voice conversion** were built and measured, then dropped:
  RVC sounded metallic at ~230 ms latency and the runtime added ~23 MB plus `DirectML.dll`
  ([`research/phase-8-rvc.md`](research/phase-8-rvc.md),
  [`research/phase-8-runtime.md`](research/phase-8-runtime.md)). There is no `crates/voice-ai`.

---

## 10. Logging and diagnostics

* `tracing` in `core-service`, `routing`, `mic-device` and the Tauri layer
  (`app/src-tauri/src/logging.rs`). Daily files `koda-fx.*.log` in
  `%LOCALAPPDATA%\KodaFX\logs`, 7 kept, written synchronously so a panic reaches the disk before
  `abort`. Level via `KODA_FX_LOG` (`EnvFilter` syntax, default `info`).
* Panic hook logs thread, location and backtrace.
* Real-time threads never log; their counters are sampled by the control side.
* Settings › About: open the logs folder and "Copy diagnostic report" (version, Windows build,
  device names, engine state, last 50 warnings/errors with the home folder masked;
  `core-service/src/diagnostics.rs`). Nothing is sent anywhere.
* Notices (`app/src-tauri/src/notices.rs`) are kept until the frontend asks for them, because
  most happen before it listens (for example a quarantined settings file).

---

## 11. Installer and first run

```mermaid
flowchart LR
    SETUP["Koda FX Setup.exe<br/>(tools/setup, Tauri 2)"] -->|"/S /D=dir"| NSIS["embedded NSIS installer<br/>(Tauri bundler)"]
    NSIS --> INSTALLED["%LOCALAPPDATA%\Koda FX\koda-fx.exe"]
    SETUP -->|"setup-handoff.json"| DATA["%APPDATA%\KodaFX"]
    SETUP -->|"koda-fx.exe --quit"| RUNNING["running instance"]
    INSTALLED --> FR["first-run wizard<br/>components → quick setup → tour"]
    FR -->|"elevated VBCABLE_Setup_x64.exe"| VBC["VB-Cable driver<br/>(user-downloaded)"]
```

* **NSIS** (Tauri bundler, `bundle.targets = ["nsis"]`): per-user, no admin, English/Spanish,
  WebView2 bootstrapper, static CRT, DeepFilterNet model embedded in the exe, no extra DLLs.
* **Koda FX Setup** (`tools/setup` + UI in `app/src/setup`): embeds the NSIS payload at build
  time, drives it silently, provides install/upgrade/repair/downgrade/uninstall with the app's
  design system, closes a running app with `--quit`, rolls back a cancelled fresh install, and
  falls back to the classic NSIS UI when WebView2 is missing. Built by
  `scripts/build-setup.ps1`. Details: [`installer.md`](installer.md).
* **First run** (`crates/system-setup`, `core-service/src/first_run.rs`,
  `app/src/lib/setup`): VB-Cable is never bundled or downloaded; the app finds the official
  driver pack the user downloaded, extracts it with Windows `tar.exe` into a fresh temp folder,
  checks the Authenticode signer, launches the installer elevated and tracks whether a restart
  is pending (exit codes 3010/1641, CfgMgr32 `DN_NEED_RESTART` / `CM_PROB_NEED_RESTART` on the
  `VBAudioVACWDM` node, boot-time comparison). Progress survives app and Windows restarts.
* **Start with Windows** (`tauri-plugin-autostart`): a `Run` entry named `Koda FX` with
  `--autostart`, which starts hidden in the tray.

---

## 12. UI, i18n and design system

* **SvelteKit 5** static build (`@sveltejs/adapter-static`) inside WebView2; Svelte 5 runes
  stores; routes: Home, Voice, Effects, Soundboard, Stream Safe (`/mixer`), Device, Settings, plus
  development galleries `/dev/primitives` and `/dev/audio`.
* **Design system** (`app/src/lib/ui`): "Retro-Mod Flat" — flat solid colour blocks, hard
  offset shadows, condensed uppercase type. Tokens in `tokens.css`; five themes (`retro-cream`
  default, `midnight-mod`, `mint-soda`, `sunset-tape`, `mono-ink`), accent colours, reduced
  motion. Own primitives (buttons, switches, menus, dialogs, tooltips, popovers, toasts), an
  SVG icon set, and Canvas audio controls (knob, fader, meters at 60 fps, spectrum, waveform,
  draggable EQ curve, sortable strip). No third-party UI kit.
* **Window**: frameless with a custom title bar; close-to-tray; single instance; tray menu with
  mute, stream mode, presets and engine switch (labels from the same dictionaries,
  `core-service/src/locale.rs`).
* **i18n** (`app/src/lib/i18n`): dependency-free `t("semantic.key")`, `en.json` (default) and
  `es.json`. No hard-coded UI strings. `crates/core-service/tests/i18n_coverage.rs` checks that
  every parameter, option, module, preset, unit and error code the backend can send has a label
  in both files and that both files define the same keys.

---

## 13. Testing strategy and tooling

| Layer | How it is tested |
|---|---|
| DSP modules (`fs-dsp`, `fs-voice-fx`, `fs-denoise-hq`, `fs-echo-cancel`) | Unit tests per module with synthetic signals: frequency response against the analytic biquad response, stability (no NaN/inf with extreme inputs), bit-exact bypass, latency declared = impulse delay; behaviour tests (pitch accuracy, vocoder intelligibility proxies, auto-tune staircases). |
| Real-time safety | `tests/realtime_alloc.rs`-style tests install a counting global allocator that counts only on opted-in threads and assert zero allocations/deallocations in `process`, parameter changes and `reset` (`fs-dsp`, `fs-voice-fx`, `fs-soundboard`, `fs-denoise-hq`, `fs-echo-cancel` including a strength swap, engine post-mix). |
| Engine logic | The supervisor is a pure state machine tested exhaustively with a fake clock and a fake backend (`supervisor/core_tests.rs`, `fake.rs`); drift controller, policy and resampler have closed-loop and spectral tests; the monitor path is measured offline (`threads/monitor_tests.rs`). |
| Hardware and OS | `#[ignore]` live tests run by hand: `engine_failure_live`, routing policy round-trips, session enumeration, "Listen" reading, first-run probes, the setup's `real_install_cycle`. |
| Measurements | `#[ignore]` probes run in `--release` with `--nocapture` (pitch quality/latency/CPU, vocoder/auto-tune CPU); `cargo bench -p fs-dsp` (Criterion) for per-module and chain cost. |
| Core service | Pure-logic tests (presets, migrations, sanitising, app-profile matching/restoring, first-run transitions, Stream Safe findings, recovery backoff, diagnostics masking) and `i18n_coverage`. |
| Frontend | `svelte-check` (`npm run check`); plain `node:test` tests for logic modules (`*.test.js` in `app/src/lib`); visual review against the mock backend (`npm run dev`, scenario query strings such as `?setup=cable_missing`). |
| CI | `.github/workflows/ci.yml` on `windows-latest`: frontend build + `npm run check`, `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`. |

Research tools under `tools/` (Phase 0) are kept as workspace members: `hid-monitor` (read-only
HID dump/monitor), `latency-probe` (WASAPI periods, end-to-end latency, `cable-loop`,
`mute-watch`, exclusive render experiment) and `loopback-probe` (per-process loopback include and
exclude modes).

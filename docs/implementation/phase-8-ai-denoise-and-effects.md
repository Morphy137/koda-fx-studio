# Phase 8 — AI: high-quality denoise (voice AI discarded) and the effects catalog

**Status:** done in reduced scope (2026-11-19 to 2026-11-24).

| Task | Outcome |
|---|---|
| 0.8 / 8.3–8.5 RVC voice conversion, model manager, "AI voices" UI | **Discarded** after a working prototype: fast on the GPU, but judged metallic and unnatural, with ~230 ms delay. |
| 8.1 ONNX Runtime + DirectML | **Discarded**: implemented and measured, but without voice AI it had no consumer and added ~23 MB to the exe plus `DirectML.dll` and the VC++ runtime. Not merged. |
| 8.2 DeepFilterNet 3 as "High quality" denoise | **Done** (`crates/denoise-hq`), CPU only. |
| 8.6 Effects catalog | **Done** (`EffectsMarketModal`). |
| 8.7 16 new DSP effects (25 in total) | **Done** (`crates/voice-fx`). Character presets using the new effects were listed as the next step. |

Sources: [`../research/phase-8-deepfilter.md`](../research/phase-8-deepfilter.md),
[`../research/phase-8-rvc.md`](../research/phase-8-rvc.md),
[`../research/phase-8-runtime.md`](../research/phase-8-runtime.md).

## 8.2 DeepFilterNet 3 (`crates/denoise-hq`)

### Crate choice

`deep_filter` 0.2.5 on crates.io only contains the DSP half of libDF (the tract inference was never
published). `deep-filter-rt` 0.2.0 is a maintained vendored copy of the inference part (tract 0.23,
ndarray 0.17) with the DFN3 model **embedded** — nothing to download — under MIT OR Apache-2.0.
No ONNX Runtime needed, so 8.2 did not depend on 8.1.

### Measurements (release, 48 kHz mono, 480-sample hop)

| | RNNoise | DFN3 |
|---|---|---|
| Mean time per frame | 0.037 ms | 0.20 ms (p99 0.34 ms; first frames up to 2.8 ms while tract warms up) |
| Real-time factor | 0.004 | 0.02 (~2 % of one core) |
| Latency in the app | 10 ms | 50 ms |
| Hiss in word gaps (synthetic) | −16.6 dB | −26.8 dB |

The synthetic "speech" columns of the report are not a quality verdict (the model partly treats a
synthetic buzz as noise); the A/B is meant to be done by ear.

### Integration design

`tract` allocates inside `process`, so DFN3 **never runs in the audio callback**:

```mermaid
sequenceDiagram
    participant A as Audio thread (HqDenoiser)
    participant W as DFN worker (MMCSS Pro Audio)
    A->>W: frame k (gen tag + 480 samples/channel) via SPSC
    W->>W: DfTract inference
    W-->>A: enhanced frame k via SPSC
    Note over A: frame k is played at k+2 hops (20 ms transport)<br/>model delay 30 ms → 50 ms declared
    Note over A: late result → dry frame plays, late result discarded on arrival
```

* `hq.rs` — `HqDenoiser`: `PIPELINE_FRAMES = 2 × 480` (the worker has one hop, 10 ms, to answer),
  `MODEL_DELAY_FRAMES = 3 × 480` (10 ms STFT overlap + two frames of look-ahead),
  `LATENCY_FRAMES = 2400` (50 ms). The dry path is delayed by the same amount so mix and the
  attenuation floor stay phase aligned.
* `worker.rs` — frames are `1 + channels × 480` floats: a generation tag then the samples. A reset
  bumps the generation; stale frames are dropped by whichever side reads them, so the timeline can
  never drift. The worker registers with MMCSS "Pro Audio".
* `selector.rs` — `DenoiseSelector` is the denoise module's processor and owns both engines behind
  one `DenoiserParams` (`denoise.engine` = `standard` | `high_quality`, plus the shared `mix` and
  `attenuation_limit_db`). Switching: **steady → warming** (incoming engine reset and fed the live
  signal while the old one is heard; DFN3's model is loaded in the background on request) **→
  fading** (30 ms crossfade) → steady. Nothing loads and no CPU is used until "High quality" is
  picked.
* The chain now re-publishes its total latency every block, because an engine switch changes it
  without any bypass command.
* `denoise.engine` is additive: old presets and settings lack it and default to `standard`, so the
  file format stayed at version 1. Factory presets keep RNNoise.
* The UI's voice meter shows DFN3's local-SNR estimate when it is active.

## Discarded: RVC and ONNX Runtime

Recorded so the work is not repeated blindly:

* **RVC v2** (HuBERT/ContentVec + RMVPE + synthesizer) exported to ONNX and run with ONNX Runtime
  1.31 + DirectML on an RX 9060 XT: ~20 ms per 100 ms block (p95), RTF 0.20, estimated
  ~160–264 ms end to end depending on block size; the CPU path could not keep up below 300 ms
  blocks. Pipeline fixes (unvoiced pitch filling, `.index` retrieval, level) did not make it sound
  natural.
* **ONNX Runtime layer** (`crates/voice-ai`, never merged): static `onnxruntime.lib`, delay-loaded
  `DirectML.dll`, DXGI adapter selection with CPU fallback and recorded reason, a generic SPSC
  inference worker. It grew the release exe from 9.0 MiB to 30.6 MiB and added `MSVCP140*.dll`.

## 8.6 Effects catalog

`app/src/lib/screens/effects/EffectsMarketModal.svelte` with metadata in `fx-catalog.js`
(category and displayed latency per effect) replaced the old "add effect" sheet:

* Modal of ~92 % × 88 % of the screen, two columns, clean header ("Effects Catalog").
* Real-time search (case- and diacritic-insensitive), multi-select filters in a popover —
  categories **Voice, Spaces, Retro & Radio, Fun**; status Favourites / In use / Not added — and
  sorting.
* Cards reuse `CardTile`/`CardGrid` (shared with the FX chain section); effects already in use get
  a diagonal-stripe `muted` style; favourites persist in the UI preferences.
* Live inspector with the effect's real controls (`FxModuleControls`, shared with `FxModuleCard`),
  info popover, monitor listening and Add/Remove; settings persist until reset or removal.
* Accessibility pass (2026-11-24): option fields on their own rows, segmented controls fall back to
  a `Select` when labels do not fit, one-column layout below 960 px (container query), initial
  focus in the search box, roving focus in each card shelf (from 50 to 8 tab stops),
  `aria-current` for the selected card, a live result counter.

## 8.7 Sixteen new effects (`crates/voice-fx/src/effects/`)

All are allocation-free `Processor`s with bit-exact bypass at `mix = 0`, registered in
`crates/core-service/src/modules.rs` in a natural order before the limiter. `MAX_CHAIN_SLOTS` was
raised to 64 to fit them.

| Category | Effect (`id`) | Algorithm (from the module docs) | Latency |
|---|---|---|---|
| Voice | Harmonizer (`fx_harmonizer`) | Up to two `PitchFormantShifter` voices at preset intervals (octave up/down, fifth, third...) plus a latency-matched dry line, stereo spread | 40 ms |
| Voice | Doubler / chorus (`fx_chorus`) | 2–4 fractional delay taps modulated by quadrature LFOs, cubic Hermite interpolation, stereo spread | 0 |
| Voice | Whisper (`fx_whisper`) | 14 log-spaced band-pass filters (150–6500 Hz) whose RMS envelopes modulate matching bands of deterministic breath noise, plus a de-voiced high-pass layer and a tone low-pass | 0 |
| Voice | Distortion (`fx_distortion`) | Overdrive / fuzz / blown-mic waveshapers with reference-level gain compensation, DC blocker and tone low-pass | 0 |
| Spaces | 8D audio (`fx_spatial_8d`) | Circular LFO with equal-power panning, interaural time difference up to ~0.6 ms, head-shadow low-pass behind the head, short cross-channel early reflections | 0 |
| Spaces | Underwater (`fx_underwater`) | 4th-order resonant low-pass (~350–1400 Hz from `depth`) with a swell LFO, envelope-driven band-pass "bubble" chirps (only while speaking), short diffused reflections | 0 |
| Spaces | Shimmer reverb (`fx_shimmer`) | 8-line Hadamard FDN with an in-loop two-grain +12 st pitch shifter feeding part of the tail back an octave up, per-line tone damping | 0 |
| Spaces | Reverse echo (`fx_reverse_echo`) | Circular buffer with damped feedback read backwards by two Hann-windowed grains offset by half a grain | 0 |
| Retro & Radio | Vintage tape / vinyl (`fx_vintage_tape`) | Tape: band roll-off, incommensurate wow/flutter delay modulation, soft saturation, hiss, micro-dropouts; vinyl: phono EQ, wow, rumble, deterministic crackle and pops | 0 |
| Retro & Radio | Bad signal / packet loss (`fx_packet_loss`) | 20–120 ms packets; an `xorshift64` PRNG drops packets to silence or freezes the last good chunk, with 2 ms ramps/crossfades | 0 |
| Retro & Radio | Cyber sweep (`fx_cyber_sweep`) | Flanger (0.3–8 ms modulated delay, feedback ≤ 0.85) or 6-stage all-pass phaser swept logarithmically | 0 |
| Fun | Fan / tremolo (`fx_tremolo`) | `y = x·[1 − depth·(1 − LFO(shape))]`, LFO morphing from a smoothed square ("desk fan") to a sine | 0 |
| Fun | Censor bleep (`fx_bleep`) | Replaces the voice by a sine with a 5 ms crossfade; latched or **hold-to-bleep** from the UI button and a global shortcut | 0 |
| Fun | Stutter (`fx_stutter`) | Above a voice-energy threshold, a PRNG captures a `slice_ms` slice and repeats it N times with 2 ms crossfades | 0 |
| Fun | Wobble / vibrato (`fx_wobble`) | Fractional delay line modulated by three incommensurate sines (drunk) or one sine (vibrato) | 0 |
| Fun | 8-bit synth (`fx_voice_synth`) | YIN-tracked pitch with glide and octave offset drives a PolyBLEP square/saw or triangle oscillator shaped by the voice envelope and a low-pass | 0 declared |

Note: `fx-catalog.js` displays 25 ms for the 8-bit synth while its processor declares 0 frames of
latency; the other displayed latencies match the declared values.

## Testing

* `crates/denoise-hq/tests/hq.rs` (declared model delay, lazy model load, dry mix = input delayed
  by the declared latency, hiss removal without NaN, stereo, click-free engine switching that
  changes the declared latency, fallback when the model never loads) and
  `realtime_alloc.rs`.
* `fs-voice-fx`: 208 tests at the end of 8.7, including `effects_realtime_alloc.rs` for the new
  modules; `fs-core-service` 423 tests including `i18n_coverage`; 76 frontend `node:test` tests
  including `fx-catalog.test.js`; `svelte-check` 0/0 (figures from the session log).
* Catalog checked with the mock backend at 1280×800 and 900×700 in English and Spanish.

## Known limitations / open items

* The DFN3 vs. RNNoise comparison by ear with a real voice is the acceptance criterion and is not
  recorded.
* DFN3 adds ~40 ms over RNNoise; noticeable when monitoring one's own voice.
* New character presets built on the 8.7 effects were planned but are not listed in the roadmap.

# Phase 8.2 — DeepFilterNet 3 as the "High quality" denoise engine

Evaluation of DeepFilterNet 3 (DFN3) inference on the CPU as an alternative to RNNoise for the
denoise module. Measured on a Windows 11 development PC (Windows 11, release build, 48 kHz mono) with the
throw-away benchmark described at the end.

## Verdict

**Viable on the CPU, no ONNX Runtime needed.** DFN3 costs about 2 % of one core, well inside the
10 ms frame budget, so task 8.2 did not have to wait for the `voice-ai` runtime (8.1).

## Which crate

| Candidate | Result |
| --- | --- |
| `deep_filter` 0.2.5 (crates.io) | **Not usable.** It is only the DSP half of `libDF` from 2022 (STFT/ERB transforms, dataset code). The tract inference lives behind a feature that was never published; it exists only in the git repository. |
| `deep-filter-rt` 0.2.0 | **Used.** A maintained vendored copy of the inference part of `libDF` (tract 0.23, ndarray 0.17, edition 2024) with the DFN3 model embedded: nothing to download. MIT OR Apache-2.0; the model weights carry the same licence (see its `NOTICE.md`). Requires Rust 1.96 (the repo toolchain is newer). |
| `dfn3_rs`, `hush-vani` | Not evaluated further (younger, same idea). `dfn3_rs` advertises an allocation-free path and is the fallback if tract ever becomes a problem. |

Licences of the new dependency tree are MIT / Apache-2.0 / BSD family (tract, ndarray, realfft,
rust-ini, itertools, num-complex); no GPL, no native libraries.

## Measurements

48 kHz, one channel, hop (frame) = 480 samples = 10 ms, FFT 960. 20 s of synthetic noisy
signal, release build with LTO, machine otherwise idle (three runs, same results within noise).

| | RNNoise (`nnnoiseless`) | DFN3 (`deep-filter-rt`) |
| --- | --- | --- |
| Frame / hop | 480 samples (10 ms) | 480 samples (10 ms) |
| Mean time per frame | 0.037 ms | 0.20 ms |
| p50 / p99 / p99.9 | — | 0.12 / 0.34 / 0.44 ms |
| Worst frame | 0.12 ms | 2.4–2.8 ms (the first frames, while tract warms up); steady state < 0.45 ms |
| Real-time factor | 0.004 | **0.02 (about 2 % of one core)** |
| Algorithmic latency | 10 ms (aligned blocks) | **30 ms** (10 ms STFT overlap + 2 frames of look-ahead) |
| Latency in the app | 10 ms | **50 ms** (30 ms + 20 ms of frame transport, see below) |
| Model load | instant | not timed separately (well under the 5 s of the whole benchmark), in the background, on first use |
| Binary size of the benchmark | 1.2 MB | 28.9 MB (about +27 MB: 8.3 MB of ONNX weights plus tract) |

A debug build is roughly 10 times slower (the workspace profile builds dependencies with
`opt-level = 2`, which is enough in `tauri dev`).

Peak 2.8 ms is still far below the 10 ms budget, but tract allocates inside `process`, so DFN3
**does not run in the audio callback**. It runs on its own worker thread (registered with MMCSS
"Pro Audio") fed through lock-free SPSC rings; see "Integration".

### Quality on synthetic speech

The test signal is a voiced harmonic source with formants and word gaps plus white hiss and rumble
(clean −28.8 dBFS, noise −40.9 dBFS). Measured in the word gaps and on speech samples, delay
compensated:

| | Noise in the gaps | Speech SI-SDR | Speech level |
| --- | --- | --- | --- |
| Noisy input | −40.9 dBFS | 13.2 dB | −27.5 dBFS |
| RNNoise | −57.6 dBFS (−16.6 dB) | 17.7 dB | −27.8 dBFS |
| DFN3 | −67.7 dBFS (**−26.8 dB**) | −5.7 dB | −35.9 dBFS |

DFN3 removes about 10 dB more steady hiss than RNNoise, which is what is heard as residual
hiss. **The speech columns must not be read as a verdict:** a synthetic buzz is not speech, so the
model partly treats it as noise (level −8 dB, SI-SDR drops). Only listening to real voice settles
how natural it sounds; the A/B below is the way to do it.

## Integration

* New crate `crates/denoise-hq` (`fs-denoise-hq`) holds the heavy dependency; `fs-dsp` stays
  free of it. It adds `HqDenoiser` (the worker-thread engine) and `DenoiseSelector` (the module
  processor that owns both engines).
* **Transport**: the audio thread cuts 10 ms frames and pushes them to the worker through an SPSC
  ring; results come back two hops later. Latency = 2 hops of transport (20 ms, which leaves the
  worker 10 ms to answer) + 30 ms model = **50 ms**, declared through `latency_frames()`. The dry
  path is delayed by the same amount so dry/wet blends stay phase aligned.
* **Overruns**: if a result is late, the dry signal plays for that frame (never silence) and the
  late result is discarded when it arrives, so the timeline cannot drift. Frames carry a
  generation tag so a reset invalidates everything in flight.
* **Controls**: `denoise.engine` (`standard` / `high_quality`), plus the existing `mix` and
  `attenuation_limit_db` (same semantics for both engines: the limit is a floor on the dry share).
  The voice meter shows DFN3's local-SNR estimate.
* **Switching is click-free**: the incoming engine is reset and fed the live signal while the old
  one is still heard; once it has produced real output (its latency plus one hop) the two are
  cross-faded over 30 ms. If the model is still loading, the old engine keeps playing until it is
  ready. Nothing is loaded and no CPU is used until the user picks "High quality".
* The chain now re-publishes its total latency every block, since an engine switch changes it
  without any bypass/insert command.
* **Presets**: `denoise.engine` is an additive parameter. Older presets and settings simply lack
  the key and fall back to `standard` (the registry defaults missing values), so the file format
  version stays 1 and no migration is needed. The built-in presets keep RNNoise.

## How to A/B it by ear

1. Voice screen → Denoise → switch **Engine** between Standard and High quality while speaking
   (the switch cross-fades, so it can be done live). Use the headphone monitor with the mic gain
   you really use.
2. Judge three things: (a) residual hiss and fan noise between words, (b) whether the voice
   stays natural (watch for a "swallowed" or watery voice, especially on soft endings), (c)
   keyboard and mouse clicks.
3. Lower **Max cut** (for example 20–30 dB) if the high-quality engine sounds too aggressive;
   it behaves identically on both engines.
4. Note that High quality adds about 40 ms over Standard; it is fine for chat and streaming, but
   noticeable if you monitor your own voice through the app.
5. To compare recorded audio offline, the benchmark writes `noisy.wav`, `rnnoise.wav` and
   `dfn3.wav` (16-bit mono, 48 kHz) of the synthetic signal; it can be pointed at a real
   recording the same way.

## Method

Throw-away benchmark (not committed): a 20 s synthetic signal, `deep_filter_rt::tract::DfTract`
and `nnnoiseless::DenoiseState` driven frame by frame with `Instant` timing, release profile with
`lto = true`, `codegen-units = 1`, `panic = "abort"`, `strip = true`. Delays were compensated by
the engines' reported latency. The binary-size figure compares a stripped executable that only
links `nnnoiseless` with one that also links `deep-filter-rt`.

# Phase 2 — Voice chain (`crates/dsp`)

**Status:** tasks 2.1–2.10 done (2026-11-11). **2.11 (tests) is still unchecked** in the roadmap:
frequency-response, stability and bypass tests exist, and a Criterion benchmark was added later
(`crates/dsp/benches/dsp.rs`, 2026-11-18), but the acceptance measurement (whole chain < 3 % CPU)
and the blind A/B by ear are not recorded. Branch: `feature/voice-chain`.

**Goal:** a "studio" voice: noise suppression, gate, EQ, compressor, de-esser, saturation and a
limiter, all real-time safe, plus meters and factory presets.

## Chain layout

Order (default): input gain → denoise → gate → EQ → compressor → de-esser → saturation →
limiter → output gain, with a loudness meter at the end. Every module is always inserted;
"enabled" only clears the chain's bypass flag (a 10 ms crossfade). The seven middle modules can
be reordered by the user (Phase 3); since Phase 4 the voice-FX block sits right before the
limiter. Assembly and wiring: `crates/core-service/src/modules.rs`, `chain.rs`,
`chain_order.rs`.

Latency added by the chain: 12.5 ms (10 ms RNNoise + 2.5 ms limiter look-ahead), 13.15 ms with
saturation (31-frame oversampler round trip). Estimated mic → cable latency at the time: ~36.5 ms.

## Modules and algorithms

All modules implement `fs_dsp::processor::Processor`, take lock-free parameters
(`fs_dsp::param`), ramp parameter changes (typically 20 ms) and allocate only in `prepare`.

### Biquads — `crates/dsp/src/biquad.rs` (2.1)

RBJ Audio EQ Cookbook designs (low/high-pass, band-pass, notch, peaking, low/high shelf),
run in **transposed direct form II**:

```text
y[n]  = b0·x[n] + s1
s1    = b1·x[n] − a1·y[n] + s2
s2    = b2·x[n] − a2·y[n]
```

For a peaking band with `A = 10^(G/40)`, `ω0 = 2π·f0/fs`, `α = sin ω0 / (2Q)`:
`b = [1 + αA, −2cos ω0, 1 − αA]`, `a = [1 + α/A, −2cos ω0, 1 − α/A]`, normalised by `a0`.
Designs never fail: frequency is clamped to `0.49·fs`, Q and gain to fixed ranges, NaN replaced
by defaults. `BiquadCoefficients` evaluates the exact response `|H(e^{jω})|` off the audio
thread for the UI's EQ curve.

### 8-band parametric EQ — `eq.rs` (2.4)

`EQ_BAND_COUNT = 8`, gain ±24 dB, Q up to 18, frequency up to 20 kHz. The audio thread works in
32-frame control periods (counted across blocks, so output does not depend on block size); while
a parameter ramps (frequency in the log domain, gain in dB, Q, over 20 ms) coefficients are
redesigned once per period. Enabling/disabling a band ramps its gain to 0 dB (exact identity
for bells/shelves) or crossfades with the dry signal for gain-less kinds.

### Noise gate / expander — `gate.rs` (2.2)

* Detector: 5 ms RMS of the stereo-linked level.
* States: *Closed* opens when the level reaches `threshold`; *Open* re-arms a hold timer while the
  level stays above `threshold − hysteresis` and closes when the hold (default 150 ms) expires.
* Attenuation while closed: `range` for a hard gate (ratio ≥ 100), otherwise the expander slope
  `(threshold − level)·(ratio − 1)` dB, capped at `range` (default −60 dB). The attenuation glides
  in dB with `attack` (opening, default 2 ms) or `release` (closing, default 200 ms).
* **Learn silence:** while learning, the gate passes audio and fills a fixed histogram of the
  detector level (0.5 dB bins, −100…0 dBFS). On stop, the 95th percentile is the noise floor and
  `threshold = floor + 7 dB`. Reused by the first-run wizard (9.1) to measure the room.

### Compressor — `compressor.rs` (2.5)

Feed-forward, stereo-linked peak level in dBFS. Gain computer with a quadratic soft knee; with
`over = level − threshold`, `slope = 1 − 1/ratio` and knee width `W`:

```text
reduction = 0                                  if over ≤ −W/2
          = slope·(over + W/2)² / (2W)         if |over| < W/2
          = slope·over                         if over ≥  W/2
```

The reduction (dB) is smoothed by a branching peak follower (attack when rising, release when
falling; each reaches 63 % of a step after its time constant). Output
`y = x·((1 − mix) + mix·10^(−reduction/20)·makeup)` (parallel compression). Reductions below
`1e−5` dB count as zero, so release tails end in exact pass-through instead of a denormal-prone
decay. Gain reduction is published for the meter. Defaults: −18 dB, 3:1, 6 dB knee, 10 ms /
120 ms.

### De-esser — `deesser.rs` (2.6)

Split-band with a complementary all-pass split: `band = (x − A(x))/2` (an RBJ band-pass,
`Q = 1`, centre default 6.5 kHz), `rest = x − band`. Gain reduction `g ≤ 1` applies to the band
only: `out = x − (1 − g)·band`. Because the band-pass has zero phase at its centre, a reduction of
`R` dB is delivered as exactly `R` dB there (a high-pass split cannot, due to phase lag near the
crossover), and a 300 Hz tone changes by < 0.01 dB at full range. Sidechain dynamics as in the
compressor (default −30 dB, 4:1, 12 dB range).

### Saturation with 2× oversampling — `saturation.rs`, `oversampling.rs` (2.7)

* Oversampler: one 63-tap Kaiser-windowed (β = 9) **half-band FIR** used for both interpolation
  and decimation. Every second tap is zero and the centre tap is 0.5, so in polyphase form each
  direction costs 33 multiplications per base-rate sample. Linear phase means the round trip is
  an integer delay (31 frames), so the dry path is delay-compensated exactly.
* Shaper: `tanh` soft clip (symmetric, odd harmonics) or an off-centre curve (asymmetric, even
  harmonics) followed by a 10 Hz DC blocker. The wet gain keeps a −12 dBFS reference sine at
  the same RMS regardless of drive.

### Look-ahead limiter — `limiter.rs` (2.8)

Ceiling −1 dBFS, look-ahead `L` (default 2.5 ms), release default 80 ms:

1. Stereo-linked peak into a sliding-window maximum over `L + 1` frames (monotonic deque in a
   fixed ring).
2. Required gain `M[t] = min(1, ceiling / window_peak)`.
3. Release: `M'` follows `M` down instantly and recovers exponentially (on the deficit `1 − M'`).
4. Attack: the applied gain is the box average of the last `L + 1` values of `M'`, so it ramps
   linearly and reaches its target exactly when the peak leaves the delay line.

Since every `M` in the window of a sample already accounts for that sample's peak, their average
does too: `|output| ≤ ceiling` for **sample peaks** (true inter-sample peaks can exceed it by a
fraction of a dB). Non-finite input counts as 0 and input is clamped to ±1000.

### RNNoise denoise — `denoise.rs` (2.3)

Wraps the pure-Rust port `nnnoiseless` (480-sample frames, 16-bit-scaled floats, so input is
×32768 and output ÷32768). Two modes chosen in `prepare`: **frame-aligned** (block a multiple of
480 → 10 ms latency, RNNoise's own look-back) and **FIFO** (any block size → 20 ms). The dry path
is delayed equally so mix and the "max cut" floor stay phase aligned. Real-time care:

* `nnnoiseless`' FFTs allocate lazily **per thread** on first use: `warm_up_current_thread` runs
  on the audio thread when the engine prepares the chain. This is also why modules are never
  inserted or removed while the engine runs (`core-service/src/chain.rs`).
* The library has no in-place reset: spare states are built in `prepare` and swapped on `reset`.
* The very first output frame (documented fade-in artefacts) is replaced by silence; an
  unexpected unaligned block passes through dry and is counted.

### Meters — `meter.rs`, `loudness.rs` (2.9)

Peak and RMS through two atomics per meter. Loudness follows ITU-R BS.1770-4: K-weighting (a
~+4 dB high shelf at ~1.68 kHz and an RLB high-pass at ~38 Hz, coefficients derived with the
bilinear transform and checked against the published 48 kHz set), mean square in 10 ms
sub-blocks, momentary (400 ms) and short-term (3 s) windows:

```text
L = −0.691 + 10·log10( Σ_channels mean(z²) )   LUFS, floor −70 LUFS
```

### Factory presets — `core-service/src/presets.rs` (2.10)

`natural`, `podcast`, `radio` (renamed "Announcer" in the UI on 2026-11-14), `gaming`, `warm`. A
preset lists only the values that differ from DSP defaults. Tuning note in the source: speech on
the K688 peaks near −18 dBFS with RMS near −34 dBFS, so the first thresholds (−20 to −26 dB) were
rarely crossed and every preset sounded alike; thresholds moved to −30…−38 dB with bolder EQ and
saturation. Later (2026-11-15) the presets got deeper noise suppression (30 dB natural/warm, 40 dB
podcast/radio).

## Parameter model

Built here and used ever since: `core-service/src/params.rs` (descriptors + targets) and
`registry.rs` (defaults, validation, sanitising). The UI panel of this phase was *generated* from
the descriptors (en/es labels), and Phase 3 replaced it with the visual Voice screen.

## Problems hit and fixes

* `CABLE Output` was picked automatically as the microphone → excluded from automatic capture.
* Presets indistinguishable on the K688 → retuned against measured speech levels (see above).

## Testing

* `crates/dsp/tests/frequency_response.rs`: sines run through the biquads and the EQ, demodulated
  in steady state and compared with the RBJ analog prototype warped by the bilinear transform
  (derived independently of the coefficient code).
* `stability.rs`: no NaN/inf with extreme inputs and parameters.
* `bypass.rs`: a bypassed module, or a fully bypassed chain, reproduces its input exactly
  (delayed by its declared latency).
* `realtime_alloc.rs`: counting global allocator (per opted-in thread) proving zero allocations in
  `process`, parameter changes and `reset` for the heavy processors.
* Measured separately (release): RNNoise 0.43 % and saturation 0.24 % of a 10 ms block.
* `cargo bench -p fs-dsp`: every module and two full chains (Natural, Radio) at 480 and 1024
  frames.
* Verified to the cable with all five presets switched live: engine running, exclusive mode,
  0 glitches.

## Known limitations

* RNNoise barely reduces steady white noise at mid level (~1 dB in synthetic tests) while it
  removes 27–48 dB of low and pink noise; Phase 8 added DeepFilterNet 3 for hiss.
* The gate has no look-ahead and can clip soft word onsets.
* The limiter controls sample peaks, not true peaks.
* The bypass crossfade does not compensate RNNoise's latency.
* Presets and defaults were reasoned, not tuned by ear; the blind A/B is pending.

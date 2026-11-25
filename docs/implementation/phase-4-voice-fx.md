# Phase 4 — Voice FX (`crates/voice-fx`)

**Status:** tasks 4.1–4.10 checked (merged into `development` on 2026-11-15, three rounds plus
quality passes until 2026-11-16). The roadmap notes the effects were tuned against synthetic
measurements and only partly checked by ear with a real voice. Branches: `feature/voice-fx`
(rounds 1–3), `feature/voice-fx-pitch`, `feature/voice-fx-effects`, `feature/voice-ux`.

**Goal:** replace Voicemod for fun with friends: pitch and formant shifting, robot, radio, echo,
reverb, vocoder, auto-tune, character presets, global shortcuts and an Effects screen.

Primary sources: [`../research/phase-4-pitch.md`](../research/phase-4-pitch.md),
[`../research/phase-4-vocoder-autotune.md`](../research/phase-4-vocoder-autotune.md) (Spanish).

## Owner decisions (2026-11-14)

* **Pitch in pure Rust with an own PSOLA** (no C++ dependency): latency and CPU preferred over
  quality at extreme shifts. Signalsmith Stretch stayed as plan B.
* **Position:** effects after the compressor and before the limiter, so they get a clean voice
  and the limiter still protects the output.
* **Algorithmic reverb** (feedback delay network), generated in code, no files. Convolution with
  the user's files moved to task 5.6.
* CPU/latency optimisation at the end, with measurements; real-time rules are never postponed.

## Crate layout

```text
crates/voice-fx/src/
  pitch/   detect.rs (YIN) · psola.rs (TD-PSOLA) · formant.rs (grain resampler) · mod.rs (PitchFormantShifter) · autotune.rs
  effects/ ring_mod.rs · bitcrusher.rs · radio.rs · delay.rs · reverb.rs (FDN) · vocoder.rs · ...
```

Every effect implements `fs_dsp::Processor`, takes atomic parameters with ramps and was audited
for allocations, panic paths and unstable feedback.

## Wiring into the chain (rounds 2–3)

`crates/core-service/src/modules.rs` registers each effect as an `fx_*` module (parameters such
as `fx_pitch.semitones`). The FX block is fixed and inserted immediately before the limiter
(`chain_order::slot_ids`); in this phase it was `fx_autotune, fx_pitch, fx_vocoder, fx_ringmod,
fx_bitcrusher, fx_radio, fx_delay, fx_reverb` (Phase 8 extended it to 25). Effects are off by
default; a master switch toggles the whole block.

**Bypass with latency.** Delaying the dry path to match a 40 ms effect produced a cut to silence
when enabling and a jump when the fade ended. The chain now feeds the effect while the dry
signal keeps playing until its declared latency has elapsed, then crossfades; disabling fades
straight to the undelayed signal (`crates/dsp/src/chain.rs`).

## Algorithms

### Pitch detection — YIN (`pitch/detect.rs`)

The input is decimated to ~12 kHz (`decimation = ⌊fs / 12000⌋`) and the YIN cumulative mean
normalised difference is evaluated every 10 ms over a ~34 ms window for 60–500 Hz:

```text
d(τ)  = Σ_j (x_j − x_{j+τ})²
d'(τ) = d(τ) · τ / Σ_{k=1..τ} d(k)          (d'(0) = 1)
```

Period selection: the **first** local minimum whose `d'` is no more than 0.05 worse than the best
one; voiced if `d' < 0.30`. Out-of-range energy checks before and after decimation reject false
voices (620 Hz and 11.9 kHz tones were once detected).

*Quality fix (2026-11-15):* the original rule accepted minima up to `best × 1.25 + 0.01`; with
real voices, consecutive glottal pulses differ slightly, twice the period then matched better
and the detector dropped an octave intermittently. PSOLA got a doubled period and duplicated or
dropped cycles: ripple, dropouts and a wrong output pitch. With the new rule, ripple at 160 Hz
fell from 5.5–7.0 dB to 1.9–2.8 dB and the off-harmonic residual from 22–45 % to 1–2 %
(measurements on a synthetic "demanding" vowel, `tests/pitch_quality.rs`).

### TD-PSOLA (`pitch/psola.rs`)

Time-domain pitch-synchronous overlap-add on a fixed-size history with absolute indexing:

* **Voiced path.** Analysis epochs are pitch marks centred on maxima of a reference channel,
  spaced by the detected period `P`. Synthesis epochs are spaced `P / α` with pitch ratio
  `α = 2^(semitones/12)`; each synthesis epoch takes the nearest analysis grain (grains are
  repeated or skipped as needed), windowed with a Hann window of two periods, and overlap-adds:

  ```text
  y[n] = Σ_k w(n − t_k^s) · x_k(n − t_k^s + t_{m(k)}^a)
  ```

  A smoothed level compensation (gain capped at 8×) and a per-grain DC correction keep the
  level steady.
* **Unvoiced path (2026-11-16).** Hiss, fricatives and breath used to be synthesised with grains of
  a fixed 160 Hz period, which amplitude-modulated the noise into a buzz. Unvoiced input now keeps
  the analysis spacing (ratio 1, no repetition), is not snapped to peaks, uses two-hop (10 ms)
  Hann windows that sum flat, and normalises each overlap by the measured correlation between
  neighbouring grains (amplitude sum when identical, power sum when uncorrelated). A random
  per-grain offset proportional to `|ratio − 1|` breaks the comb ("repetition pitch") that
  resampled neighbours created. The two paths cross-fade with equal power: 3 ms into voice,
  10 ms into noise; the last voiced period is held for 30 ms.
* **Latency:** a fixed **1920 frames (40 ms)** at 48 kHz. With neutral controls the output is the
  input delayed by exactly 1920 frames (impulse test, max error 0.0). Active-path events move by
  a few ms around that nominal alignment (measured 26.9–42.5 ms for particular signals).
* **Stereo:** independent detection per channel; matching pitches share grain timing.

### Formants (`pitch/formant.rs`, `pitch/mod.rs`)

The roadmap suggested an LPC or cepstral envelope; the implementation instead **resamples each
pitch-synchronous grain** by the formant ratio `β = 2^(formant_semitones/12)` (clamped to
0.5–2, i.e. ±12 semitones) with a 32-tap, 64-phase windowed-sinc interpolator whose cutoff falls
as `0.94/β` when compressing (anti-aliasing). Stretching a grain moves its spectral envelope by
`β` while PSOLA keeps the epoch spacing that sets F0, so pitch and formants are independent.
Measured reach on a 120 Hz vowel with a 1.2 kHz envelope peak: requested −12/−6/+6/+12 st gave
−12.00/−6.17/+5.83/+12.00 st.

CPU (release, 480-frame blocks, mono): 0.55–1.7 % of a block depending on settings, up to 2.2 %
when voiced and noise paths cross-fade; worst observed block 0.70 ms.

### Auto-tune (`pitch/autotune.rs`, round 3)

Reuses the detector and PSOLA unchanged. `f0 → MIDI note m = 69 + 12·log2(f0/440)`; the target is
the nearest allowed note of the key/scale (chromatic, major, natural minor, major/minor
pentatonic) with 0.25-semitone hysteresis, forgotten after 150 ms without voice. Correction
`Δ = (target − m)·amount`, clamped to ±6 st, smoothed by a one-pole with `speed_ms` (0 = hard
snap), then `α = 2^(Δ/12)`. Without voice the correction is held 50 ms and relaxes to exactly 1,
where PSOLA's neutral path takes over with the same 40 ms latency. Measured: synthetic tones 30
cents off land within 0.2 cents of the note.

### Vocoder (`effects/vocoder.rs`, round 3)

Channel vocoder, zero latency, 16–32 bands log-spaced 100 Hz–8 kHz (≤ 0.45·fs).

* Analysis: 4th-order band-passes (two RBJ band-pass sections) with Q set so neighbours cross at
  −3 dB; each band tracks **power** (attack 8 ms, release `release_ms`) and takes its square root.
* Carrier: band-limited pulse train (difference of two polyBLEP sawtooths) and white noise mixed
  with constant power (`cos θ`, `sin θ`); both are spectrally flat. When 35–60 % of the voice
  energy is above 2 kHz (fricatives) the carrier switches to noise.
* Synthesis: carrier through an identical bank, each band normalised to unit power (equivalent
  noise bandwidth), alternating polarity between neighbours (two-section filters are ~180° apart
  at the crossover and cancelled to −10 dB without it), multiplied by the voice envelope, summed.
* Changing `bands` is smoothed as a continuous value: band `i` has gain `clamp(bands − i, 0, 1)`.

Intelligibility fix (2026-11-16): the original sawtooth carrier lost power per band as `1/f`
(18 dB tilt, F2/F3 and consonants up to −8 dB), 2nd-order filters leaked formants and a 2 ms peak
follower read glottal bursts as peaks. Envelope correlation (STOI-like proxy) rose from 0.84 to
0.91 and fricative energy above 3 kHz from −4.5 dB to −0.06 dB (`tests/vocoder_intelligibility.rs`).

### Colour effects (round 1)

| Effect | File | Algorithm |
|---|---|---|
| Ring modulator | `effects/ring_mod.rs` | `y = x·sin(2π f_c t)` blended with the dry signal; produces `|f ± f_c|` and suppresses the original pitch. |
| Bitcrusher | `effects/bitcrusher.rs` | Zero-order-hold downsampling then uniform mid-tread quantisation `q(x) = Δ·round(x/Δ)`, `Δ = 2/2^bits`. |
| Radio / phone / walkie | `effects/radio.rs` | Cascaded 2nd-order Butterworth HP + LP band-pass, `tanh` drive, deterministic static noise, lock-free push-to-talk start/end beeps, band-pass again. |
| Echo / delay | `effects/delay.rs` | Pre-allocated circular delay lines; feedback strictly < 1 through a one-pole low-pass damping filter; ping-pong in stereo. |
| Algorithmic reverb | `effects/reverb.rs` | Pre-delay → 2 all-pass diffusers → **8-line Hadamard FDN** with per-line low-pass damping. Base delays at 48 kHz `[997, 1153, 1327, 1559, 1801, 2089, 2381, 2687]` scaled by size; per-line gain `g_i = 10^(−3·m_i / (RT60·fs))` so the tail decays 60 dB in RT60 regardless of size. Factory settings room, bathroom, hall/cave, cathedral. |

The Hadamard matrix `H₈/√8` is orthogonal, so the lossless network energy is preserved and the
damping/`g_i` alone set the decay; feedback is capped at 0.9995.

## Characters and UX (4.8–4.10)

* **Characters** (`crates/core-service/src/characters.rs`): an independent preset domain that only
  sets `fx_*` parameters — `none`, `high`, `deep`, `chipmunk`, `giant`, `demon`, `alien`, `ghost`,
  `robot`, `child`, `elder`, `radio`, `megaphone`, `synth`, `tuned`. Pitch voices were made more
  extreme and at least 2 st apart (`pitch_voices_are_ordered_and_clearly_apart`); `ghost` became a
  noise-carrier vocoder whisper with a 10 Hz ring-mod tremble in a huge reverb; `tuned` uses C
  major pentatonic so the steps are audible in speech.
* **User characters** as `.fscharacter` files (save, rename, delete); built-ins can be edited and
  hidden (`characters\factory\` overrides and `hidden.json`, "Restore factory voices"). Editing
  marks the active voice "modified" with Save / Revert / Save as new; unsaved edits are not
  restored at launch.
* **Global shortcuts** (`tauri-plugin-global-shortcut`, `app/src-tauri/src/shortcuts.rs`,
  bindings validated and persisted by `core-service/src/shortcuts.rs`): next/previous voice, toggle
  effects, hold-for-effect. Later extended to the whole app (see [`../shortcuts.md`](../shortcuts.md)).
* **Effects screen**: voice grid with live preview through the monitor, favourites, a per-module
  editor; with auto-tune and pitch both on (80 ms) the UI warns about latency.

## Testing

`crates/voice-fx/tests/`: `pitch_acceptance`, `pitch_quality`, `pitch_latency`, `pitch_onset`,
`pitch_unvoiced`, `pitch_transitions`, `pitch_stereo`, `pitch_gain`, `vocoder_behavior`,
`vocoder_intelligibility`, `autotune_behavior`, `ghost_character`, and allocation tests
(`pitch_realtime_alloc`, `vocoder_autotune_alloc`, `effects_realtime_alloc`). Measurement probes
are `#[ignore]` and run in release with `--nocapture`. End to end,
`autotune_key_and_scale_choices_change_the_tuned_note` (in `core-service/src/modules.rs`) drives the
real parameter closures and DSP.

Signalsmith Stretch was prototyped in isolation (2560-frame blocks, 53 ms latency) and in an
experimental integration that measured worse (6.5 dB ripple, 17 dropouts) while the octave error
was still present; it was removed and never added as a dependency.

## Known limitations

* All quality numbers come from synthetic signals; ripple and residual do not measure roughness
  or naturalness. Real-voice listening is still the open item for most characters.
* 40 ms is the nominal PSOLA alignment, not a bound for every transient.
* The vocoder is robotic by design on vowels (carrier periodicity 0.92–0.95); bands above 8 kHz
  are outside its range.
* Echo and reverb can exceed full scale with high feedback: they rely on the limiter after them.

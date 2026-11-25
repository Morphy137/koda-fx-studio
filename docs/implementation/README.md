# Koda FX — Implementation notes

How Koda FX was built, phase by phase: goals, design decisions and trade-offs, the modules and
types involved, algorithms (with formulas where they matter), problems found and how they were
solved, testing, and what is still open.

Start with [`../architecture.md`](../architecture.md) for the system as it is today. These notes
are the history behind it and are grounded in the code under `crates/`, `app/` and `tools/`, the
phase reports in [`../research/`](../research/) and the session log at the end of
[`../roadmap.md`](../roadmap.md) (the roadmap and the research reports are in Spanish; these
notes are in English).

## Phases

| Phase | Document | Status |
|---|---|---|
| 0 | [Research and prototypes](phase-0-research.md) — WASAPI latency, VB-Cable, Discord capture, K688 descriptors, per-process loopback | Done |
| 1 | [Audio engine](phase-1-audio-engine.md) — WASAPI threads, exclusive cable, drift compensation, supervisor | Done (some manual tests pending) |
| 2 | [Voice chain](phase-2-voice-chain.md) — biquads, EQ, gate, compressor, de-esser, saturation, limiter, RNNoise, loudness, presets | Done except 2.11 (CPU budget and A/B not recorded) |
| 3 | [UI foundation](phase-3-ui-foundation.md) — design system, controls, persistence, tray, i18n | Done |
| 4 | [Voice FX](phase-4-voice-fx.md) — YIN, TD-PSOLA, formants, auto-tune, vocoder, FDN reverb, characters, shortcuts | Done |
| 5 | [Soundboard](phase-5-soundboard.md) — decoding, real-time player, post-chain mix, feedback warning, convolution reverb | Done (5.6 implemented; checkbox still open in the roadmap) |
| 6 | [Stream Safe](phase-6-stream-safe.md) — sessions, per-app routing, findings, stream mode | 6.2–6.4, 6.6 done; 6.1 deferred; **6.5 open** |
| 7 | [Microphone hardware](phase-7-mic-hardware.md) — any-mic generalisation, endpoint level/mute, synced mute, Device screen | Done (7.2, 7.5, 7.6 discarded) |
| 8 | [AI denoise and effects catalog](phase-8-ai-denoise-and-effects.md) — DeepFilterNet 3, discarded RVC/ONNX, catalog, 16 new effects | Done in reduced scope |
| — | [Acoustic echo cancellation](echo-cancellation.md) — AEC3 (`sonora`), process-loopback reference, aligner, presets | Done (live speaker test pending) |
| 9 | [Polish and 1.0](phase-9-polish-and-release.md) — 9.1/9.1b first run, 9.2 app profiles, 9.3 autostart, 9.4 robustness, 9.6/9.6b installers | **9.5, 9.7, 9.8 open** |

## Reading guide

* **Real-time audio:** Phase 1 (threads, drift, supervisor), then Phase 2 (the `Processor`
  contract in practice), then Phase 5 (post-chain mixing) and Phase 8 (worker-thread inference).
* **DSP algorithms:** Phase 2 (filters and dynamics) and Phase 4 (pitch, formants, vocoder,
  reverb), with the measurements in `../research/phase-4-*.md`.
* **Windows integration:** Phase 0 (WASAPI facts), Phase 6 (undocumented routing API, session
  enumeration), Phase 7 (endpoint volume, device properties), Phase 9 (VB-Cable install,
  autostart, installers).

## Conventions used in these notes

* Paths are repository-relative. Crate names are the folder names (`crates/dsp`); the Cargo
  package names are prefixed `fs-` (`fs-dsp`), a leftover of the project's former name.
* "Measured" figures come from the research reports or the session log and name their method;
  anything not measured is called out as such.
* Dates are the dates recorded in `roadmap.md`.

## Related documents

[`../proposal.md`](../proposal.md) (scope) · [`../roadmap.md`](../roadmap.md) (progress) ·
[`../adr/`](../adr/) (decisions) · [`../research/`](../research/) (measurements) ·
[`../protocol-k688.md`](../protocol-k688.md) · [`../installer.md`](../installer.md) ·
[`../shortcuts.md`](../shortcuts.md)

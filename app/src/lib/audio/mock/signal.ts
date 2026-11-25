// Signal model of the simulated engine: a believable stream of speech (phrases with syllable
// rhythm and pauses over a quiet room), what the voice chain would do to it, and the matching
// meters, spectrum bands and waveform buckets. Not DSP: just enough behaviour to design against.
import type { ChainMeters, VisualFrame } from "../types";
import { bandsFrom, responseDb, type ValueReader } from "./eq";

/** Latency of the chain without the denoiser, of RNNoise, and of DeepFilterNet 3 (frames at 48 kHz). */
const BASE_LATENCY_FRAMES = 960;
const DENOISER_LATENCY_FRAMES = 480;
const HQ_DENOISER_LATENCY_FRAMES = 2400;
/** Delay of AEC3 (its filter bank), frames at 48 kHz. */
const ECHO_CANCEL_LATENCY_FRAMES = 432;
const FRAMES_PER_MS = 48;

const BAND_COUNT = 48;
const BAND_MIN_HZ = 40;
const BAND_MAX_HZ = 20_000;
const FLOOR_DB = -90;
const SILENCE_DB = -120;
const LUFS_FLOOR = -70;
const SAMPLE_RATE = 48_000;
const BUCKET_MS = 10;

const SPEECH_SILENT_DB = -58;
const SPEECH_SPAN_DB = 26;
const ROOM_NOISE_DB = -64;
const CREST_DB = 9;
const SYLLABLE_HZ = 4.2;
const PHRASE_MIN_MS = 1800;
const PHRASE_SPREAD_MS = 2600;
const PAUSE_MIN_MS = 900;
const PAUSE_SPREAD_MS = 1600;
const ENVELOPE_ATTACK_MS = 15;
const ENVELOPE_RELEASE_MS = 110;
const SIBILANCE_RATE_PER_SECOND = 2.2;
const SIBILANCE_MS = 140;
const SPECTRUM_ATTACK_MS = 30;
const SPECTRUM_DECAY_MS = 300;
const GAIN_REDUCTION_ATTACK_MS = 8;
const GAIN_REDUCTION_RELEASE_MS = 120;
const MOMENTARY_MS = 400;
const SHORT_TERM_MS = 3000;
const LOUDNESS_OFFSET_DB = 0.7;

const BAND_CENTRES_HZ = Array.from({ length: BAND_COUNT }, (_, index) => {
  const ratio = BAND_MAX_HZ / BAND_MIN_HZ;
  const low = BAND_MIN_HZ * Math.pow(ratio, index / BAND_COUNT);
  const high = BAND_MIN_HZ * Math.pow(ratio, (index + 1) / BAND_COUNT);
  return Math.sqrt(low * high);
});

/** What the simulator needs to know about the current chain settings and mute states. */
export interface SimControls extends ValueReader {
  muted: boolean;
  hardwareMuted: boolean;
  /** The user is running the gate's "learn silence" pass. */
  gateLearning: boolean;
}

export interface SimOutput {
  inputPeak: number;
  inputRms: number;
  outputPeak: number;
  outputRms: number;
  meters: ChainMeters;
  visual: VisualFrame | null;
  /** Mean room-noise level seen this step, for the gate's learn run (dBFS). */
  roomNoiseDb: number;
}

const toLinear = (db: number) => Math.pow(10, db / 20);
const powerSum = (a: number, b: number) => 10 * Math.log10(Math.pow(10, a / 10) + Math.pow(10, b / 10));
const smoothFactor = (dtMs: number, tauMs: number) => 1 - Math.exp(-dtMs / tauMs);
const clamp = (value: number, min: number, max: number) => Math.min(max, Math.max(min, value));
const round = (value: number, step: number) => Math.round(value / step) * step;

/** Relative level of a voice band (dB), before the overall level is added. */
function voiceShape(frequencyHz: number): number {
  const octave = Math.log2(frequencyHz);
  const tilt = -9 * Math.max(0, octave - Math.log2(150));
  const lowRoll = frequencyHz < 100 ? -12 * Math.log2(100 / frequencyHz) : 0;
  const bump = (centreHz: number, gainDb: number, widthOctaves: number) =>
    gainDb * Math.exp(-Math.pow(octave - Math.log2(centreHz), 2) / (2 * widthOctaves * widthOctaves));
  return tilt + lowRoll + bump(250, 6, 0.6) + bump(700, 4, 0.5) + bump(1500, 3, 0.6) + bump(3000, 2, 0.5);
}

const SHAPE_DB = BAND_CENTRES_HZ.map(voiceShape);
const NOISE_DB = BAND_CENTRES_HZ.map((frequency) => -78 - 3 * Math.log2(frequency / 1000));
const SIBILANCE_WEIGHT = BAND_CENTRES_HZ.map((frequency) =>
  Math.exp(-Math.pow(Math.log2(frequency / 6500), 2) / (2 * 0.5 * 0.5)),
);

export class SignalSimulator {
  #clockMs = 0;
  #speaking = false;
  #phaseEndsMs = 0;
  #level = 0;
  #sibilanceMs = 0;
  #gateOpen = false;
  #gateReductionDb = 0;
  #compressorReductionDb = 0;
  #deesserReductionDb = 0;
  #limiterReductionDb = 0;
  #momentary = LUFS_FLOOR;
  #shortTerm = LUFS_FLOOR;
  #bucketDebtMs = 0;
  #bucketIndex = 0;
  #inputSpectrum = new Float32Array(BAND_COUNT).fill(FLOOR_DB);
  #outputSpectrum = new Float32Array(BAND_COUNT).fill(FLOOR_DB);
  #voiceProbability = 0;

  /** Restarts the visualiser's bucket counter (the backend does when the visualiser is enabled). */
  resetVisual(): void {
    this.#bucketIndex = 0;
    this.#bucketDebtMs = 0;
    this.#inputSpectrum.fill(FLOOR_DB);
    this.#outputSpectrum.fill(FLOOR_DB);
  }

  step(dtMs: number, controls: SimControls, wantVisual: boolean): SimOutput {
    this.#advanceSpeech(dtMs);
    const inputDb = this.#inputLevel(controls);
    const noiseOnlyDb = ROOM_NOISE_DB + controls.value("input_gain.gain_db");
    const inputPeakDb = inputDb + CREST_DB * clamp((this.#level + 0.35) / 1.35, 0.1, 1) + Math.random() * 2;

    const output = this.#runChain(dtMs, controls, inputDb, inputPeakDb);
    const silenced = controls.muted;
    const outputRmsDb = silenced ? SILENCE_DB : output.rmsDb;
    const outputPeakDb = silenced ? SILENCE_DB : output.peakDb;

    this.#updateLoudness(dtMs, silenced ? LUFS_FLOOR : outputRmsDb - LOUDNESS_OFFSET_DB);

    const highQuality = controls.choice("denoise.engine") === "high_quality";
    const denoiseFrames = !controls.flag("denoise.enabled") ? 0 : highQuality ? HQ_DENOISER_LATENCY_FRAMES : DENOISER_LATENCY_FRAMES;
    const echoFrames = controls.flag("echo_cancel.enabled") ? ECHO_CANCEL_LATENCY_FRAMES : 0;
    const latencyFrames = BASE_LATENCY_FRAMES + denoiseFrames + echoFrames;
    const echoOn = controls.flag("echo_cancel.enabled");
    const meters: ChainMeters = {
      echo_cancel: {
        state: echoOn ? "idle" : "no_reference",
        erle_db: null,
        delay_ms: null,
      },
      gate: {
        gain_reduction_db: this.#gateReductionDb,
        open: this.#gateOpen,
        level_db: inputDb,
        learned_floor_db: null,
        learning: controls.gateLearning,
      },
      compressor: { gain_reduction_db: this.#compressorReductionDb },
      deesser: { gain_reduction_db: this.#deesserReductionDb },
      limiter: { gain_reduction_db: this.#limiterReductionDb },
      denoise: {
        voice_probability: this.#voiceProbability,
        active: controls.flag("denoise.enabled"),
        hq_status: controls.choice("denoise.engine") === "high_quality" ? "ready" : "idle",
      },
      momentary_lufs: this.#momentary,
      short_term_lufs: this.#shortTerm,
      latency_frames: latencyFrames,
      latency_ms: latencyFrames / FRAMES_PER_MS,
    };

    return {
      inputPeak: controls.hardwareMuted ? 0 : toLinear(inputPeakDb),
      inputRms: controls.hardwareMuted ? 0 : toLinear(inputDb),
      outputPeak: silenced || controls.hardwareMuted ? 0 : toLinear(outputPeakDb),
      outputRms: silenced || controls.hardwareMuted ? 0 : toLinear(outputRmsDb),
      meters,
      visual: wantVisual
        ? this.#visualFrame(dtMs, controls, inputDb, inputPeakDb, outputRmsDb, outputPeakDb, silenced)
        : null,
      roomNoiseDb: noiseOnlyDb,
    };
  }

  #advanceSpeech(dtMs: number): void {
    this.#clockMs += dtMs;
    if (this.#clockMs >= this.#phaseEndsMs) {
      this.#speaking = !this.#speaking;
      const span = this.#speaking
        ? PHRASE_MIN_MS + Math.random() * PHRASE_SPREAD_MS
        : PAUSE_MIN_MS + Math.random() * PAUSE_SPREAD_MS;
      this.#phaseEndsMs = this.#clockMs + span;
    }
    const seconds = this.#clockMs / 1000;
    const syllable = 0.5 + 0.5 * Math.sin(2 * Math.PI * SYLLABLE_HZ * seconds + 0.9 * Math.sin(2 * Math.PI * 0.37 * seconds));
    const target = this.#speaking ? 0.3 + 0.7 * Math.pow(syllable, 0.7) : 0;
    const tau = target > this.#level ? ENVELOPE_ATTACK_MS : ENVELOPE_RELEASE_MS;
    this.#level += (target - this.#level) * smoothFactor(dtMs, tau);
    this.#sibilanceMs = Math.max(0, this.#sibilanceMs - dtMs);
    if (this.#speaking && Math.random() < SIBILANCE_RATE_PER_SECOND * (dtMs / 1000)) this.#sibilanceMs = SIBILANCE_MS;
    this.#voiceProbability = clamp(this.#level * 1.1, 0, 1);
  }

  #inputLevel(controls: SimControls): number {
    const speechDb = SPEECH_SILENT_DB + SPEECH_SPAN_DB * this.#level + controls.value("input_gain.gain_db");
    const noiseDb = ROOM_NOISE_DB + controls.value("input_gain.gain_db") + (Math.random() - 0.5);
    return powerSum(speechDb, noiseDb);
  }

  /** Rough behaviour of the chain: gate, compressor, de-esser, makeup, limiter. */
  #runChain(
    dtMs: number,
    controls: SimControls,
    inputDb: number,
    inputPeakDb: number,
  ): { rmsDb: number; peakDb: number } {
    let levelDb = inputDb;
    const gateOn = controls.flag("gate.enabled");
    const threshold = controls.value("gate.threshold_db");
    const hysteresis = controls.value("gate.hysteresis_db");
    if (!gateOn) this.#gateOpen = true;
    else if (inputDb > threshold) this.#gateOpen = true;
    else if (inputDb < threshold - hysteresis) this.#gateOpen = false;
    const gateTarget = gateOn && !this.#gateOpen ? -controls.value("gate.range_db") : 0;
    this.#gateReductionDb = this.#follow(this.#gateReductionDb, gateTarget, dtMs);
    levelDb -= this.#gateReductionDb;

    if (controls.flag("compressor.enabled")) {
      const over = levelDb - controls.value("compressor.threshold_db");
      const ratio = Math.max(1, controls.value("compressor.ratio"));
      const target = over > 0 ? over * (1 - 1 / ratio) * controls.value("compressor.mix") : 0;
      this.#compressorReductionDb = this.#follow(this.#compressorReductionDb, target, dtMs);
      const makeup = controls.flag("compressor.auto_makeup")
        ? -controls.value("compressor.threshold_db") * (1 - 1 / ratio) * 0.5
        : controls.value("compressor.makeup_db");
      levelDb += makeup - this.#compressorReductionDb;
    } else {
      this.#compressorReductionDb = this.#follow(this.#compressorReductionDb, 0, dtMs);
    }

    const sibilant = this.#sibilanceMs > 0;
    const deesserTarget =
      controls.flag("deesser.enabled") && sibilant
        ? Math.min(controls.value("deesser.range_db"), 3 + controls.value("deesser.ratio") * 1.2)
        : 0;
    this.#deesserReductionDb = this.#follow(this.#deesserReductionDb, deesserTarget, dtMs);
    levelDb -= this.#deesserReductionDb * 0.4;

    if (controls.flag("saturation.enabled")) levelDb += controls.value("saturation.output_db") + controls.value("saturation.drive_db") * 0.15;
    levelDb += controls.value("output_gain.gain_db");

    let peakDb = levelDb + (inputPeakDb - inputDb);
    const ceiling = controls.value("limiter.ceiling_db");
    const limiterOn = controls.flag("limiter.enabled");
    const limiterTarget = limiterOn ? Math.max(0, peakDb - ceiling) : 0;
    this.#limiterReductionDb = this.#follow(this.#limiterReductionDb, limiterTarget, dtMs);
    levelDb -= this.#limiterReductionDb;
    peakDb -= this.#limiterReductionDb;
    return { rmsDb: levelDb, peakDb: limiterOn ? Math.min(peakDb, ceiling) : peakDb };
  }

  #follow(current: number, target: number, dtMs: number): number {
    const tau = target > current ? GAIN_REDUCTION_ATTACK_MS : GAIN_REDUCTION_RELEASE_MS;
    const next = current + (target - current) * smoothFactor(dtMs, tau);
    return Math.abs(next) < 0.01 ? 0 : next;
  }

  #updateLoudness(dtMs: number, lufs: number): void {
    const floor = Math.max(lufs, LUFS_FLOOR);
    this.#momentary += (floor - this.#momentary) * smoothFactor(dtMs, MOMENTARY_MS);
    this.#shortTerm += (floor - this.#shortTerm) * smoothFactor(dtMs, SHORT_TERM_MS);
  }

  #visualFrame(
    dtMs: number,
    controls: SimControls,
    inputDb: number,
    inputPeakDb: number,
    outputRmsDb: number,
    outputPeakDb: number,
    silenced: boolean,
  ): VisualFrame {
    const eqGains = this.#eqGains(controls);
    const delta = outputRmsDb - inputDb;
    const sibilance = this.#sibilanceMs > 0 ? 1 : 0;
    const attack = smoothFactor(dtMs, SPECTRUM_ATTACK_MS);
    const decay = smoothFactor(dtMs, SPECTRUM_DECAY_MS);
    for (let band = 0; band < BAND_COUNT; band++) {
      const voiced = inputDb - 6 + SHAPE_DB[band] + 10 * sibilance * SIBILANCE_WEIGHT[band] + (Math.random() - 0.5) * 3;
      const inputTarget = Math.max(FLOOR_DB, powerSum(voiced, NOISE_DB[band] + controls.value("input_gain.gain_db")));
      this.#inputSpectrum[band] += (inputTarget - this.#inputSpectrum[band]) * (inputTarget > this.#inputSpectrum[band] ? attack : decay);
      const outputTarget = silenced ? FLOOR_DB : Math.max(FLOOR_DB, inputTarget + delta + eqGains[band]);
      this.#outputSpectrum[band] += (outputTarget - this.#outputSpectrum[band]) * (outputTarget > this.#outputSpectrum[band] ? attack : decay);
    }

    this.#bucketDebtMs += dtMs;
    const count = Math.floor(this.#bucketDebtMs / BUCKET_MS);
    this.#bucketDebtMs -= count * BUCKET_MS;
    const firstBucket = this.#bucketIndex;
    this.#bucketIndex += count;
    const inputAmplitude = toLinear(inputPeakDb);
    const outputAmplitude = silenced ? 0 : toLinear(outputPeakDb);
    const buckets = (amplitude: number) => {
      const min: number[] = [];
      const max: number[] = [];
      for (let index = 0; index < count; index++) {
        const wobble = 0.55 + 0.45 * Math.random();
        min.push(round(-Math.min(1, amplitude * wobble * (0.6 + 0.4 * Math.random())), 0.001));
        max.push(round(Math.min(1, amplitude * wobble * (0.6 + 0.4 * Math.random())), 0.001));
      }
      return { first_bucket: firstBucket, min, max };
    };

    return {
      sample_rate: SAMPLE_RATE,
      input: {
        spectrum: Array.from(this.#inputSpectrum, (level) => round(level, 0.1)),
        waveform: buckets(inputAmplitude),
      },
      output: {
        spectrum: Array.from(this.#outputSpectrum, (level) => round(level, 0.1)),
        waveform: buckets(outputAmplitude),
      },
      dropped_samples: { input: 0, output: 0 },
    };
  }

  #eqGains(controls: SimControls): number[] {
    if (!controls.flag("eq.enabled")) return new Array<number>(BAND_COUNT).fill(0);
    return responseDb(bandsFrom(controls), BAND_CENTRES_HZ);
  }
}

// Static data of the simulated backend. The parameter descriptors, defaults and factory presets are
// HAND-DERIVED from `crates/core-service/src/{modules,presets}.rs` and the DSP defaults in
// `crates/dsp/src/*` (ranges and defaults copied from their `FloatParam::new(...)` calls). If the
// Rust tables change, update this file; it is only used by `npm run dev` in a plain browser.
import type { ParamDescriptor, ParamKind, ParamUnit, ParamValue } from "../params";
import type { AudioDevice } from "../types";

export const DEFAULT_CHAIN_ORDER = [
  "denoise",
  "gate",
  "eq",
  "compressor",
  "deesser",
  "saturation",
  "limiter",
];
export const FACTORY_PRESET_IDS = ["natural", "podcast", "radio", "gaming", "warm"] as const;
export const DEFAULT_PRESET_ID = "natural";
export const CHARACTER_IDS = [
  "none",
  "high",
  "deep",
  "chipmunk",
  "giant",
  "demon",
  "alien",
  "ghost",
  "robot",
  "child",
  "elder",
  "radio",
  "megaphone",
  "synth",
  "tuned",
] as const;
export const DEFAULT_CHARACTER_ID = "none";
export const DEFAULT_FX_ENABLED = true;

const EQ_BAND_COUNT = 8;
const EQ_BAND_KINDS = ["low_pass", "high_pass", "band_pass", "notch", "peaking", "low_shelf", "high_shelf"];
const EQ_PEAKING_FREQUENCIES_HZ = [150, 350, 800, 1800, 3800, 7000];
const BUTTERWORTH_Q = Math.SQRT1_2;
const GAIN_LIMIT_DB = 24;

/** One float, bool or choice descriptor with the fields of `audio_describe_params`. */
function descriptor(
  module: string,
  group: string | null,
  name: string,
  kind: ParamKind,
  unit: ParamUnit,
  min: number,
  max: number,
  defaultValue: ParamValue,
  options: string[] = [],
  step: number | null = null,
): ParamDescriptor {
  const id = group ? `${module}.${group}.${name}` : `${module}.${name}`;
  return { id, module, group, name, kind, unit, min, max, default: defaultValue, options, step };
}

const float = (
  module: string,
  name: string,
  unit: ParamUnit,
  min: number,
  max: number,
  defaultValue: number,
  group: string | null = null,
) => descriptor(module, group, name, "float", unit, min, max, defaultValue);

const AUTOTUNE_KEYS = ["c", "c_sharp", "d", "d_sharp", "e", "f", "f_sharp", "g", "g_sharp", "a", "a_sharp", "b"];
const AUTOTUNE_SCALES = ["chromatic", "major", "natural_minor", "pentatonic_major", "pentatonic_minor"];

const bool = (module: string, name: string, defaultValue: boolean, group: string | null = null) =>
  descriptor(module, group, name, "bool", "none", 0, 0, defaultValue);

const enabledSwitch = (module: string) => bool(module, "enabled", true);
const disabledSwitch = (module: string) => bool(module, "enabled", false);

function eqBandDescriptors(index: number): ParamDescriptor[] {
  const group = `band${index + 1}`;
  const last = index === EQ_BAND_COUNT - 1;
  const kind = index === 0 ? "high_pass" : last ? "high_shelf" : "peaking";
  const frequency = index === 0 ? 80 : last ? 10_000 : EQ_PEAKING_FREQUENCIES_HZ[index - 1];
  const q = index === 0 || last ? BUTTERWORTH_Q : 1;
  return [
    bool("eq", "enabled", true, group),
    descriptor("eq", group, "kind", "choice", "none", 0, 0, kind, EQ_BAND_KINDS),
    float("eq", "frequency_hz", "hz", 20, 20_000, frequency, group),
    float("eq", "gain_db", "db", -GAIN_LIMIT_DB, GAIN_LIMIT_DB, 0, group),
    float("eq", "q", "none", 0.1, 18, q, group),
  ];
}

/** Descriptors in the backend's registration order (module by module, switch first). */
export function buildDescriptors(): ParamDescriptor[] {
  return [
    float("input_gain", "gain_db", "db", -GAIN_LIMIT_DB, GAIN_LIMIT_DB, 0),

    enabledSwitch("denoise"),
    descriptor("denoise", null, "engine", "choice", "none", 0, 0, "standard", ["standard", "high_quality"]),
    float("denoise", "mix", "percent", 0, 1, 1),
    float("denoise", "attenuation_limit_db", "db", 0, 100, 100),

    enabledSwitch("gate"),
    float("gate", "threshold_db", "db", -80, 0, -45),
    float("gate", "hysteresis_db", "db", 0, 12, 4),
    float("gate", "ratio", "ratio", 1, 100, 100),
    float("gate", "range_db", "db", -90, 0, -60),
    float("gate", "attack_ms", "ms", 0.1, 100, 2),
    float("gate", "hold_ms", "ms", 0, 1000, 150),
    float("gate", "release_ms", "ms", 5, 2000, 200),

    enabledSwitch("eq"),
    ...Array.from({ length: EQ_BAND_COUNT }, (_, index) => eqBandDescriptors(index)).flat(),

    enabledSwitch("compressor"),
    float("compressor", "threshold_db", "db", -60, 0, -18),
    float("compressor", "ratio", "ratio", 1, 20, 3),
    float("compressor", "knee_db", "db", 0, 24, 6),
    float("compressor", "attack_ms", "ms", 0.1, 100, 10),
    float("compressor", "release_ms", "ms", 10, 1000, 120),
    float("compressor", "makeup_db", "db", 0, 24, 0),
    bool("compressor", "auto_makeup", false),
    float("compressor", "mix", "percent", 0, 1, 1),

    enabledSwitch("deesser"),
    float("deesser", "frequency_hz", "hz", 3000, 12_000, 6500),
    float("deesser", "threshold_db", "db", -60, 0, -30),
    float("deesser", "ratio", "ratio", 1, 10, 4),
    float("deesser", "range_db", "db", 0, 24, 12),
    float("deesser", "attack_ms", "ms", 0.1, 20, 1),
    float("deesser", "release_ms", "ms", 10, 500, 60),
    bool("deesser", "listen", false),

    enabledSwitch("saturation"),
    float("saturation", "drive_db", "db", 0, 24, 3),
    float("saturation", "mix", "percent", 0, 1, 0.5),
    float("saturation", "output_db", "db", -24, 0, 0),
    descriptor("saturation", null, "character", "choice", "none", 0, 0, "symmetric", ["symmetric", "asymmetric"]),

    disabledSwitch("fx_autotune"),
    descriptor("fx_autotune", null, "key", "choice", "none", 0, 0, "c", AUTOTUNE_KEYS),
    descriptor("fx_autotune", null, "scale", "choice", "none", 0, 0, "major", AUTOTUNE_SCALES),
    float("fx_autotune", "speed_ms", "ms", 0, 400, 30),
    float("fx_autotune", "amount", "percent", 0, 1, 1),

    disabledSwitch("fx_pitch"),
    float("fx_pitch", "pitch_semitones", "none", -12, 12, 0),
    float("fx_pitch", "formant_semitones", "none", -12, 12, 0),

    disabledSwitch("fx_harmonizer"),
    descriptor("fx_harmonizer", null, "interval", "choice", "none", 0, 0, "fifth_up", [
      "octave_up",
      "octave_down",
      "fifth_up",
      "third_up",
      "power_chord",
      "angel_choir",
      "demon_choir",
    ]),
    float("fx_harmonizer", "stereo_width", "percent", 0, 1, 0.6),
    float("fx_harmonizer", "mix", "percent", 0, 1, 0.5),

    disabledSwitch("fx_chorus"),
    descriptor("fx_chorus", null, "voices", "float", "none", 2, 4, 3, [], 1),
    float("fx_chorus", "depth_ms", "ms", 0.5, 12, 4),
    float("fx_chorus", "rate_hz", "hz", 0.1, 5, 0.8),
    float("fx_chorus", "mix", "percent", 0, 1, 0.5),

    disabledSwitch("fx_whisper"),
    float("fx_whisper", "breathiness", "percent", 0, 1, 0.75),
    float("fx_whisper", "tone_hz", "hz", 1200, 6000, 3200),
    float("fx_whisper", "mix", "percent", 0, 1, 1.0),

    disabledSwitch("fx_vocoder"),
    descriptor("fx_vocoder", null, "bands", "float", "none", 16, 32, 24, [], 1),
    float("fx_vocoder", "carrier_hz", "hz", 50, 500, 110),
    float("fx_vocoder", "noise", "percent", 0, 1, 0.2),
    float("fx_vocoder", "release_ms", "ms", 5, 200, 30),
    float("fx_vocoder", "mix", "percent", 0, 1, 1),

    disabledSwitch("fx_voice_synth"),
    descriptor("fx_voice_synth", null, "waveform", "choice", "none", 0, 0, "square", [
      "square",
      "saw",
      "triangle",
    ]),
    descriptor("fx_voice_synth", null, "octave", "float", "none", -1, 1, 0, [], 1),
    float("fx_voice_synth", "mix", "percent", 0, 1, 0.9),

    disabledSwitch("fx_ringmod"),
    float("fx_ringmod", "carrier_hz", "hz", 10, 2000, 50),
    float("fx_ringmod", "mix", "percent", 0, 1, 1),

    disabledSwitch("fx_distortion"),
    descriptor("fx_distortion", null, "mode", "choice", "none", 0, 0, "overdrive", [
      "overdrive",
      "fuzz",
      "blown_mic",
    ]),
    float("fx_distortion", "drive_db", "db", 0, 36, 18),
    float("fx_distortion", "tone_hz", "hz", 1200, 12_000, 5000),
    float("fx_distortion", "mix", "percent", 0, 1, 0.85),

    disabledSwitch("fx_bitcrusher"),
    float("fx_bitcrusher", "bit_depth", "none", 1, 24, 8),
    float("fx_bitcrusher", "sample_rate_hz", "hz", 500, 192_000, 8000),
    float("fx_bitcrusher", "mix", "percent", 0, 1, 1),

    disabledSwitch("fx_vintage_tape"),
    descriptor("fx_vintage_tape", null, "mode", "choice", "none", 0, 0, "vhs_cassette", [
      "vhs_cassette",
      "vinyl",
    ]),
    float("fx_vintage_tape", "wear", "percent", 0, 1, 0.55),
    float("fx_vintage_tape", "noise", "percent", 0, 1, 0.25),
    float("fx_vintage_tape", "mix", "percent", 0, 1, 1.0),

    disabledSwitch("fx_radio"),
    float("fx_radio", "low_cut_hz", "hz", 100, 1500, 300),
    float("fx_radio", "high_cut_hz", "hz", 1000, 8000, 3200),
    float("fx_radio", "drive_db", "db", 0, 24, 10),
    float("fx_radio", "noise_level", "percent", 0, 1, 0),
    float("fx_radio", "beep_level", "percent", 0, 1, 0.5),
    float("fx_radio", "mix", "percent", 0, 1, 1),

    disabledSwitch("fx_packet_loss"),
    float("fx_packet_loss", "drop_rate", "percent", 0, 1, 0.45),
    float("fx_packet_loss", "chunk_ms", "ms", 20, 120, 50),
    float("fx_packet_loss", "freeze_chance", "percent", 0, 1, 0.6),
    float("fx_packet_loss", "mix", "percent", 0, 1, 1.0),

    disabledSwitch("fx_cyber_sweep"),
    descriptor("fx_cyber_sweep", null, "mode", "choice", "none", 0, 0, "flanger", [
      "flanger",
      "phaser",
    ]),
    float("fx_cyber_sweep", "rate_hz", "hz", 0.05, 6, 0.6),
    float("fx_cyber_sweep", "depth", "percent", 0, 1, 0.75),
    float("fx_cyber_sweep", "feedback", "percent", 0, 0.85, 0.55),
    float("fx_cyber_sweep", "mix", "percent", 0, 1, 0.7),

    disabledSwitch("fx_tremolo"),
    descriptor("fx_tremolo", null, "shape", "choice", "none", 0, 0, "fan", ["fan", "sine"]),
    float("fx_tremolo", "rate_hz", "hz", 2, 25, 11),
    float("fx_tremolo", "depth", "percent", 0, 1, 0.85),
    float("fx_tremolo", "mix", "percent", 0, 1, 1.0),

    disabledSwitch("fx_wobble"),
    descriptor("fx_wobble", null, "mode", "choice", "none", 0, 0, "drunk", ["drunk", "vibrato"]),
    float("fx_wobble", "speed_hz", "hz", 0.3, 10, 1.8),
    float("fx_wobble", "intensity", "percent", 0, 1, 0.65),
    float("fx_wobble", "mix", "percent", 0, 1, 1.0),

    disabledSwitch("fx_stutter"),
    float("fx_stutter", "chance", "percent", 0, 1, 0.55),
    float("fx_stutter", "slice_ms", "ms", 30, 180, 75),
    descriptor("fx_stutter", null, "repeats", "float", "none", 2, 6, 3, [], 1),
    float("fx_stutter", "mix", "percent", 0, 1, 1.0),

    disabledSwitch("fx_bleep"),
    descriptor("fx_bleep", null, "mode", "choice", "none", 0, 0, "hold", ["hold", "always"]),
    float("fx_bleep", "frequency_hz", "hz", 400, 2500, 1000),
    float("fx_bleep", "level_db", "db", -24, -3, -12),

    disabledSwitch("fx_underwater"),
    float("fx_underwater", "depth", "percent", 0, 1, 0.65),
    float("fx_underwater", "bubbles", "percent", 0, 1, 0.45),
    float("fx_underwater", "mix", "percent", 0, 1, 1.0),

    disabledSwitch("fx_spatial_8d"),
    float("fx_spatial_8d", "speed_hz", "hz", 0.05, 2, 0.2),
    float("fx_spatial_8d", "depth", "percent", 0, 1, 0.9),
    float("fx_spatial_8d", "room_feel", "percent", 0, 1, 0.35),
    float("fx_spatial_8d", "mix", "percent", 0, 1, 1.0),

    disabledSwitch("fx_delay"),
    float("fx_delay", "time_ms", "ms", 1, 2000, 250),
    float("fx_delay", "feedback", "percent", 0, 0.95, 0.4),
    float("fx_delay", "damping_hz", "hz", 500, 20_000, 5000),
    bool("fx_delay", "ping_pong", false),
    float("fx_delay", "mix", "percent", 0, 1, 0.3),

    disabledSwitch("fx_reverse_echo"),
    float("fx_reverse_echo", "time_ms", "ms", 120, 800, 320),
    float("fx_reverse_echo", "feedback", "percent", 0, 0.75, 0.35),
    float("fx_reverse_echo", "mix", "percent", 0, 1, 0.55),

    disabledSwitch("fx_reverb"),
    float("fx_reverb", "size", "percent", 0, 1, 0.45),
    float("fx_reverb", "decay_time_s", "none", 0.1, 10, 0.9),
    float("fx_reverb", "damping", "percent", 0, 1, 0.45),
    float("fx_reverb", "pre_delay_ms", "ms", 0, 200, 12),
    float("fx_reverb", "mix", "percent", 0, 1, 0.25),

    disabledSwitch("fx_shimmer"),
    float("fx_shimmer", "shimmer", "percent", 0, 1, 0.6),
    float("fx_shimmer", "decay_s", "none", 0.8, 8, 3.5),
    float("fx_shimmer", "tone_hz", "hz", 1500, 10_000, 5500),
    float("fx_shimmer", "mix", "percent", 0, 1, 0.45),

    disabledSwitch("fx_ir_reverb"),
    descriptor("fx_ir_reverb", null, "ir", "choice", "none", 0, 0, "none", []),
    float("fx_ir_reverb", "pre_delay_ms", "ms", 0, 200, 0),
    float("fx_ir_reverb", "mix", "percent", 0, 1, 0.3),

    enabledSwitch("limiter"),
    float("limiter", "ceiling_db", "db", -12, 0, -1),
    float("limiter", "release_ms", "ms", 10, 500, 80),

    float("output_gain", "gain_db", "db", -GAIN_LIMIT_DB, GAIN_LIMIT_DB, 0),
  ];
}

export const PARAM_DESCRIPTORS: ParamDescriptor[] = buildDescriptors();

/** Every parameter at its DSP default. */
export function defaultValues(descriptors: ParamDescriptor[]): Record<string, ParamValue> {
  return Object.fromEntries(descriptors.map((entry) => [entry.id, entry.default]));
}

/** Parameters presets never touch (they calibrate the microphone, not the sound). */
export const PRESERVED_PARAM_IDS = ["input_gain.gain_db"];

/** The values each factory preset changes from the defaults (copied from `presets.rs`). */
export const FACTORY_PRESETS: Record<string, Record<string, ParamValue>> = {
  natural: {
    "denoise.enabled": true,
    "denoise.attenuation_limit_db": 30,
    "gate.enabled": false,
    "eq.enabled": true,
    "compressor.enabled": true,
    "compressor.threshold_db": -30,
    "compressor.ratio": 2,
    "compressor.knee_db": 8,
    "compressor.attack_ms": 15,
    "compressor.release_ms": 150,
    "compressor.makeup_db": 2,
    "deesser.enabled": false,
    "saturation.enabled": false,
    "limiter.enabled": true,
    "limiter.ceiling_db": -1,
  },
  podcast: {
    "denoise.enabled": true,
    "denoise.attenuation_limit_db": 40,
    "gate.enabled": false,
    "eq.enabled": true,
    "eq.band1.frequency_hz": 90,
    "eq.band2.gain_db": 1.5,
    "eq.band3.gain_db": -4,
    "eq.band3.q": 1.2,
    "eq.band6.gain_db": 5,
    "eq.band6.q": 0.9,
    "eq.band8.gain_db": 3,
    "compressor.enabled": true,
    "compressor.threshold_db": -34,
    "compressor.ratio": 3.5,
    "compressor.knee_db": 6,
    "compressor.attack_ms": 10,
    "compressor.release_ms": 120,
    "compressor.makeup_db": 7,
    "deesser.enabled": true,
    "deesser.frequency_hz": 6500,
    "deesser.threshold_db": -40,
    "deesser.ratio": 3,
    "deesser.range_db": 8,
    "saturation.enabled": false,
    "limiter.enabled": true,
    "limiter.ceiling_db": -1.5,
  },
  radio: {
    "denoise.enabled": true,
    "denoise.attenuation_limit_db": 40,
    "gate.enabled": false,
    "eq.enabled": true,
    "eq.band1.frequency_hz": 60,
    "eq.band2.kind": "low_shelf",
    "eq.band2.frequency_hz": 160,
    "eq.band2.gain_db": 6,
    "eq.band2.q": 0.7,
    "eq.band3.gain_db": -4,
    "eq.band6.gain_db": 5,
    "eq.band6.q": 0.9,
    "eq.band8.gain_db": 4,
    "compressor.enabled": true,
    "compressor.threshold_db": -38,
    "compressor.ratio": 6,
    "compressor.knee_db": 4,
    "compressor.attack_ms": 3,
    "compressor.release_ms": 80,
    "compressor.makeup_db": 10,
    "deesser.enabled": true,
    "deesser.frequency_hz": 6000,
    "deesser.threshold_db": -42,
    "deesser.ratio": 4,
    "deesser.range_db": 10,
    "saturation.enabled": true,
    "saturation.drive_db": 8,
    "saturation.mix": 0.5,
    "saturation.character": "asymmetric",
    "limiter.enabled": true,
    "limiter.ceiling_db": -1,
    "limiter.release_ms": 60,
  },
  gaming: {
    "denoise.enabled": true,
    "denoise.attenuation_limit_db": 100,
    "gate.enabled": true,
    "gate.threshold_db": -42,
    "gate.hysteresis_db": 5,
    "gate.attack_ms": 1,
    "gate.hold_ms": 120,
    "gate.release_ms": 150,
    "eq.enabled": true,
    "eq.band1.frequency_hz": 100,
    "eq.band3.gain_db": -2,
    "eq.band6.gain_db": 2,
    "eq.band7.gain_db": -2,
    "compressor.enabled": true,
    "compressor.threshold_db": -20,
    "compressor.ratio": 3,
    "compressor.knee_db": 6,
    "compressor.attack_ms": 8,
    "compressor.release_ms": 100,
    "compressor.makeup_db": 3,
    "deesser.enabled": true,
    "deesser.frequency_hz": 7000,
    "deesser.threshold_db": -30,
    "deesser.ratio": 3,
    "deesser.range_db": 6,
    "saturation.enabled": false,
    "limiter.enabled": true,
    "limiter.ceiling_db": -1.5,
    "limiter.release_ms": 60,
  },
  warm: {
    "denoise.enabled": true,
    "denoise.attenuation_limit_db": 30,
    "gate.enabled": false,
    "eq.enabled": true,
    "eq.band1.frequency_hz": 60,
    "eq.band2.kind": "low_shelf",
    "eq.band2.frequency_hz": 200,
    "eq.band2.gain_db": 5,
    "eq.band2.q": 0.7,
    "eq.band4.gain_db": 1,
    "eq.band6.gain_db": -2,
    "eq.band7.gain_db": -3,
    "eq.band8.frequency_hz": 6000,
    "eq.band8.gain_db": -6,
    "compressor.enabled": true,
    "compressor.threshold_db": -30,
    "compressor.ratio": 2.5,
    "compressor.knee_db": 10,
    "compressor.attack_ms": 20,
    "compressor.release_ms": 180,
    "compressor.makeup_db": 3,
    "deesser.enabled": false,
    "saturation.enabled": true,
    "saturation.drive_db": 6,
    "saturation.mix": 0.5,
    "saturation.character": "asymmetric",
    "limiter.enabled": true,
    "limiter.ceiling_db": -1,
  },
};

/** The `fx_*` values each voice character sets on top of the reset FX defaults. */
export const FACTORY_CHARACTERS: Record<string, Record<string, ParamValue>> = {
  none: {},
  high: {
    "fx_pitch.enabled": true,
    "fx_pitch.pitch_semitones": 5.0,
    "fx_pitch.formant_semitones": 2.5,
  },
  deep: {
    "fx_pitch.enabled": true,
    "fx_pitch.pitch_semitones": -5.0,
    "fx_pitch.formant_semitones": -2.5,
  },
  chipmunk: {
    "fx_pitch.enabled": true,
    "fx_pitch.pitch_semitones": 12.0,
    "fx_pitch.formant_semitones": 9.0,
  },
  giant: {
    "fx_pitch.enabled": true,
    "fx_pitch.pitch_semitones": -5.0,
    "fx_pitch.formant_semitones": -9.0,
    "fx_reverb.enabled": true,
    "fx_reverb.size": 0.85,
    "fx_reverb.decay_time_s": 2.0,
    "fx_reverb.damping": 0.6,
    "fx_reverb.pre_delay_ms": 45.0,
    "fx_reverb.mix": 0.25,
  },
  demon: {
    "fx_pitch.enabled": true,
    "fx_pitch.pitch_semitones": -12.0,
    "fx_pitch.formant_semitones": -6.0,
    "fx_ringmod.enabled": true,
    "fx_ringmod.carrier_hz": 30.0,
    "fx_ringmod.mix": 0.25,
    "fx_reverb.enabled": true,
    "fx_reverb.size": 0.9,
    "fx_reverb.decay_time_s": 2.5,
    "fx_reverb.damping": 0.85,
    "fx_reverb.pre_delay_ms": 15.0,
    "fx_reverb.mix": 0.3,
  },
  alien: {
    "fx_pitch.enabled": true,
    "fx_pitch.pitch_semitones": 2.5,
    "fx_pitch.formant_semitones": -5.0,
    "fx_ringmod.enabled": true,
    "fx_ringmod.carrier_hz": 135.0,
    "fx_ringmod.mix": 0.55,
    "fx_delay.enabled": true,
    "fx_delay.time_ms": 90.0,
    "fx_delay.feedback": 0.45,
    "fx_delay.damping_hz": 6500.0,
    "fx_delay.ping_pong": true,
    "fx_delay.mix": 0.25,
  },
  ghost: {
    "fx_pitch.enabled": true,
    "fx_pitch.pitch_semitones": 0.0,
    "fx_pitch.formant_semitones": 3.0,
    "fx_vocoder.enabled": true,
    "fx_vocoder.noise": 1.0,
    "fx_vocoder.mix": 0.5,
    "fx_ringmod.enabled": true,
    "fx_ringmod.carrier_hz": 10.0,
    "fx_ringmod.mix": 0.2,
    "fx_reverb.enabled": true,
    "fx_reverb.size": 0.95,
    "fx_reverb.decay_time_s": 5.0,
    "fx_reverb.damping": 0.3,
    "fx_reverb.pre_delay_ms": 90.0,
    "fx_reverb.mix": 0.45,
  },
  robot: {
    "fx_ringmod.enabled": true,
    "fx_ringmod.carrier_hz": 50.0,
    "fx_ringmod.mix": 0.35,
    "fx_bitcrusher.enabled": true,
    "fx_bitcrusher.bit_depth": 10.0,
    "fx_bitcrusher.sample_rate_hz": 16000.0,
    "fx_bitcrusher.mix": 0.3,
    "fx_delay.enabled": true,
    "fx_delay.time_ms": 12.0,
    "fx_delay.feedback": 0.3,
    "fx_delay.damping_hz": 4000.0,
    "fx_delay.ping_pong": false,
    "fx_delay.mix": 0.18,
  },
  child: {
    "fx_pitch.enabled": true,
    "fx_pitch.pitch_semitones": 7.0,
    "fx_pitch.formant_semitones": 6.0,
  },
  elder: {
    "fx_pitch.enabled": true,
    "fx_pitch.pitch_semitones": 1.0,
    "fx_pitch.formant_semitones": -3.0,
    "fx_radio.enabled": true,
    "fx_radio.low_cut_hz": 180.0,
    "fx_radio.high_cut_hz": 5200.0,
    "fx_radio.drive_db": 4.0,
    "fx_radio.noise_level": 0.0,
    "fx_radio.beep_level": 0.0,
    "fx_radio.mix": 0.45,
  },
  radio: {
    "fx_bitcrusher.enabled": true,
    "fx_bitcrusher.bit_depth": 10.0,
    "fx_bitcrusher.sample_rate_hz": 12000.0,
    "fx_bitcrusher.mix": 0.25,
    "fx_radio.enabled": true,
    "fx_radio.low_cut_hz": 380.0,
    "fx_radio.high_cut_hz": 2900.0,
    "fx_radio.drive_db": 12.0,
    "fx_radio.noise_level": 0.0,
    "fx_radio.beep_level": 0.55,
    "fx_radio.mix": 1.0,
  },
  megaphone: {
    "fx_radio.enabled": true,
    "fx_radio.low_cut_hz": 520.0,
    "fx_radio.high_cut_hz": 3600.0,
    "fx_radio.drive_db": 18.0,
    "fx_radio.noise_level": 0.0,
    "fx_radio.beep_level": 0.0,
    "fx_radio.mix": 1.0,
    "fx_delay.enabled": true,
    "fx_delay.time_ms": 85.0,
    "fx_delay.feedback": 0.22,
    "fx_delay.damping_hz": 3500.0,
    "fx_delay.ping_pong": false,
    "fx_delay.mix": 0.25,
    "fx_reverb.enabled": true,
    "fx_reverb.size": 0.55,
    "fx_reverb.decay_time_s": 1.1,
    "fx_reverb.damping": 0.4,
    "fx_reverb.pre_delay_ms": 18.0,
    "fx_reverb.mix": 0.2,
  },
  synth: {
    "fx_vocoder.enabled": true,
    "fx_vocoder.bands": 32.0,
    "fx_vocoder.carrier_hz": 130.0,
    "fx_vocoder.noise": 0.0,
    "fx_vocoder.release_ms": 15.0,
    "fx_vocoder.mix": 1.0,
    "fx_reverb.enabled": true,
    "fx_reverb.size": 0.35,
    "fx_reverb.decay_time_s": 0.8,
    "fx_reverb.damping": 0.5,
    "fx_reverb.pre_delay_ms": 10.0,
    "fx_reverb.mix": 0.12,
  },
  tuned: {
    "fx_autotune.enabled": true,
    "fx_autotune.key": "c",
    "fx_autotune.scale": "pentatonic_major",
    "fx_autotune.speed_ms": 0.0,
    "fx_autotune.amount": 1.0,
  },
};

export const MOCK_DEVICES: AudioDevice[] = [
  {
    id: "{0.0.1.00000000}.{k688-capture}",
    name: "Microphone (FIFINE K688)",
    flow: "capture",
    is_default: true,
    kind: "microphone",
    profile: "fifine_k688",
    output_risk: null,
    usb_key: null,
  },
  {
    id: "{0.0.1.00000000}.{usb-condenser}",
    name: "Microphone (Samson Q2U USB Microphone)",
    flow: "capture",
    is_default: false,
    kind: "microphone",
    profile: null,
    output_risk: null,
    usb_key: null,
  },
  {
    id: "{0.0.1.00000000}.{realtek-array}",
    name: "Microphone Array (Realtek Audio)",
    flow: "capture",
    is_default: false,
    kind: "microphone",
    profile: null,
    output_risk: null,
    usb_key: null,
  },
  {
    id: "{0.0.1.00000000}.{line-in}",
    name: "Line In (USB Audio Interface)",
    flow: "capture",
    is_default: false,
    kind: "microphone",
    profile: null,
    output_risk: null,
    usb_key: null,
  },
  {
    id: "{0.0.0.00000000}.{cable-input}",
    name: "CABLE Input (VB-Audio Virtual Cable)",
    flow: "render",
    is_default: false,
    kind: "virtual_cable",
    profile: null,
    output_risk: null,
    usb_key: null,
  },
  {
    id: "{0.0.0.00000000}.{headphones}",
    name: "Headphones (USB Audio Device)",
    flow: "render",
    is_default: true,
    kind: "other",
    profile: null,
    output_risk: null,
    usb_key: null,
  },
  {
    id: "{0.0.0.00000000}.{speakers}",
    name: "Speakers (Realtek Audio)",
    flow: "render",
    is_default: false,
    kind: "other",
    profile: null,
    output_risk: "speakers",
    usb_key: null,
  },
];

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
): ParamDescriptor {
  const id = group ? `${module}.${group}.${name}` : `${module}.${name}`;
  return { id, module, group, name, kind, unit, min, max, default: defaultValue, options };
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

const bool = (module: string, name: string, defaultValue: boolean, group: string | null = null) =>
  descriptor(module, group, name, "bool", "none", 0, 0, defaultValue);

const enabledSwitch = (module: string) => bool(module, "enabled", true);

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

    enabledSwitch("limiter"),
    float("limiter", "ceiling_db", "db", -12, 0, -1),
    float("limiter", "release_ms", "ms", 10, 500, 80),

    float("output_gain", "gain_db", "db", -GAIN_LIMIT_DB, GAIN_LIMIT_DB, 0),
  ];
}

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
    "denoise.attenuation_limit_db": 10,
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
    "denoise.attenuation_limit_db": 12,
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
    "denoise.attenuation_limit_db": 15,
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
    "denoise.attenuation_limit_db": 10,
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

export const MOCK_DEVICES: AudioDevice[] = [
  {
    id: "{0.0.1.00000000}.{k688-capture}",
    name: "Microphone (FIFINE K688)",
    flow: "capture",
    is_default: true,
    kind: "k688",
  },
  {
    id: "{0.0.1.00000000}.{realtek-array}",
    name: "Microphone Array (Realtek Audio)",
    flow: "capture",
    is_default: false,
    kind: "other",
  },
  {
    id: "{0.0.1.00000000}.{line-in}",
    name: "Line In (USB Audio Interface)",
    flow: "capture",
    is_default: false,
    kind: "other",
  },
  {
    id: "{0.0.0.00000000}.{cable-input}",
    name: "CABLE Input (VB-Audio Virtual Cable)",
    flow: "render",
    is_default: false,
    kind: "virtual_cable",
  },
  {
    id: "{0.0.0.00000000}.{headphones}",
    name: "Headphones (USB Audio Device)",
    flow: "render",
    is_default: true,
    kind: "other",
  },
  {
    id: "{0.0.0.00000000}.{speakers}",
    name: "Speakers (Realtek Audio)",
    flow: "render",
    is_default: false,
    kind: "other",
  },
];

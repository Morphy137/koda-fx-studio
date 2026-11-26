// The parameters each module editor lays out as large controls. Everything else a module has
// is offered in its Advanced fold, so the two lists together cover every parameter.
export const ECHO_CANCEL = {
  strength: "echo_cancel.strength",
} as const;

export const DENOISE = {
  engine: "denoise.engine",
  mix: "denoise.mix",
  reduction: "denoise.attenuation_limit_db",
} as const;

export const GATE = {
  threshold: "gate.threshold_db",
  range: "gate.range_db",
  hold: "gate.hold_ms",
} as const;

export const COMPRESSOR = {
  threshold: "compressor.threshold_db",
  ratio: "compressor.ratio",
  makeup: "compressor.makeup_db",
} as const;

export const DEESSER = {
  frequency: "deesser.frequency_hz",
  threshold: "deesser.threshold_db",
  range: "deesser.range_db",
  listen: "deesser.listen",
} as const;

export const SATURATION = {
  drive: "saturation.drive_db",
  mix: "saturation.mix",
  character: "saturation.character",
} as const;

export const LIMITER = {
  ceiling: "limiter.ceiling_db",
  release: "limiter.release_ms",
} as const;

export const GAIN = {
  input: "input_gain.gain_db",
  output: "output_gain.gain_db",
} as const;

/** Parameter ids shown outside the Advanced fold, by module. */
export const ESSENTIAL_IDS: Record<string, string[]> = {
  input_gain: [GAIN.input],
  output_gain: [GAIN.output],
  echo_cancel: Object.values(ECHO_CANCEL),
  denoise: Object.values(DENOISE),
  gate: Object.values(GATE),
  compressor: Object.values(COMPRESSOR),
  deesser: Object.values(DEESSER),
  saturation: Object.values(SATURATION),
  limiter: Object.values(LIMITER),
};

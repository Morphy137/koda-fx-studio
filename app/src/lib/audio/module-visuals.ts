// How each chain module looks wherever it is drawn as a tile, card or header: its icon and hue.
// Shared by the Home overview and the Voice screen so a module keeps its colour everywhere.
import type { IconName } from "$lib/ui";
import type { Hue } from "$lib/ui/hue";

export interface ModuleVisual {
  icon: IconName;
  hue: Hue;
}

export const MODULE_VISUALS: Record<string, ModuleVisual> = {
  input_gain: { icon: "gain", hue: "blue" },
  denoise: { icon: "denoise", hue: "green" },
  gate: { icon: "noise-gate", hue: "purple" },
  eq: { icon: "equalizer", hue: "blue" },
  compressor: { icon: "compressor", hue: "orange" },
  deesser: { icon: "de-esser", hue: "red" },
  saturation: { icon: "saturation", hue: "yellow" },
  limiter: { icon: "limiter", hue: "purple" },
  output_gain: { icon: "gain", hue: "green" },
};

/** Visuals for the voice-FX modules (kept separate from `MODULE_VISUALS` so Voice never picks them up). */
export const FX_MODULE_VISUALS: Record<string, ModuleVisual> = {
  fx_autotune: { icon: "fx-autotune", hue: "green" },
  fx_pitch: { icon: "fx-pitch", hue: "purple" },
  fx_vocoder: { icon: "fx-vocoder", hue: "yellow" },
  fx_ringmod: { icon: "fx-ringmod", hue: "blue" },
  fx_bitcrusher: { icon: "fx-bitcrusher", hue: "orange" },
  fx_radio: { icon: "fx-radio", hue: "red" },
  fx_delay: { icon: "fx-delay", hue: "green" },
  fx_reverb: { icon: "fx-reverb", hue: "yellow" },
  fx_ir_reverb: { icon: "fx-reverb", hue: "blue" },
};

const FALLBACK_VISUAL: ModuleVisual = { icon: "sliders", hue: "accent" };

export function moduleVisual(moduleId: string): ModuleVisual {
  return MODULE_VISUALS[moduleId] ?? FX_MODULE_VISUALS[moduleId] ?? FALLBACK_VISUAL;
}

/** Modules that report a gain reduction in `engine.meters`. */
export const GAIN_REDUCTION_MODULES = ["gate", "compressor", "deesser", "limiter"] as const;
export type GainReductionModule = (typeof GAIN_REDUCTION_MODULES)[number];

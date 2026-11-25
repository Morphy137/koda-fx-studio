// How each chain module looks wherever it is drawn as a tile, card or header: its icon and hue.
// Shared by the Home overview and the Voice screen so a module keeps its colour everywhere.
import type { IconName } from "$lib/ui";
import type { Hue } from "$lib/ui/hue";

export interface ModuleVisual {
  icon: IconName;
  hue: Hue;
}

export const MODULE_VISUALS: Record<string, ModuleVisual> = {
  echo_cancel: { icon: "echo-cancel", hue: "orange" },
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
  fx_harmonizer: { icon: "fx-harmonizer", hue: "purple" },
  fx_chorus: { icon: "fx-chorus", hue: "blue" },
  fx_whisper: { icon: "fx-whisper", hue: "green" },
  fx_distortion: { icon: "fx-distortion", hue: "red" },
  fx_spatial_8d: { icon: "fx-spatial-8d", hue: "purple" },
  fx_underwater: { icon: "fx-underwater", hue: "blue" },
  fx_shimmer: { icon: "fx-shimmer", hue: "yellow" },
  fx_reverse_echo: { icon: "fx-reverse-echo", hue: "orange" },
  fx_vintage_tape: { icon: "fx-vintage-tape", hue: "orange" },
  fx_packet_loss: { icon: "fx-packet-loss", hue: "red" },
  fx_cyber_sweep: { icon: "fx-cyber-sweep", hue: "purple" },
  fx_tremolo: { icon: "fx-tremolo", hue: "green" },
  fx_bleep: { icon: "fx-bleep", hue: "red" },
  fx_stutter: { icon: "fx-stutter", hue: "orange" },
  fx_wobble: { icon: "fx-wobble", hue: "yellow" },
  fx_voice_synth: { icon: "fx-voice-synth", hue: "green" },
};

const FALLBACK_VISUAL: ModuleVisual = { icon: "sliders", hue: "accent" };

export function moduleVisual(moduleId: string): ModuleVisual {
  return MODULE_VISUALS[moduleId] ?? FX_MODULE_VISUALS[moduleId] ?? FALLBACK_VISUAL;
}

/** Modules that report a gain reduction in `engine.meters`. */
export const GAIN_REDUCTION_MODULES = ["gate", "compressor", "deesser", "limiter"] as const;
export type GainReductionModule = (typeof GAIN_REDUCTION_MODULES)[number];

// How a preset looks as a card: each factory preset has its own icon and colour; user presets
// take a colour from a rotation so neighbours differ.
import type { PresetEntry } from "$lib/audio";
import type { Hue, IconName } from "$lib/ui";

export interface PresetVisual {
  icon: IconName;
  hue: Hue;
}

const FACTORY_VISUALS: Record<string, PresetVisual> = {
  natural: { icon: "microphone", hue: "green" },
  podcast: { icon: "waveform", hue: "blue" },
  radio: { icon: "volume", hue: "red" },
  gaming: { icon: "pads", hue: "purple" },
  warm: { icon: "saturation", hue: "orange" },
};

const USER_HUES: Hue[] = ["yellow", "blue", "purple", "green", "red", "orange"];
const USER_ICON: IconName = "sliders";
const FALLBACK: PresetVisual = { icon: "sliders", hue: "accent" };

/** `position` is the entry's index among the user presets, used for the colour rotation. */
export function presetVisual(entry: PresetEntry, position = 0): PresetVisual {
  if (entry.kind === "factory") return FACTORY_VISUALS[entry.id] ?? FALLBACK;
  return { icon: USER_ICON, hue: USER_HUES[position % USER_HUES.length] };
}

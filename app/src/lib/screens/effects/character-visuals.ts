// Visual identity (icon and theme hue) for each built-in character voice and the clean state.
import type { CharacterEntry } from "$lib/audio";
import type { Hue, IconName } from "$lib/ui";

export interface CharacterVisual {
  icon: IconName;
  hue: Hue;
}

const CHARACTER_VISUALS: Record<string, CharacterVisual> = {
  none: { icon: "char-none", hue: "neutral" },
  high: { icon: "char-high", hue: "blue" },
  deep: { icon: "char-deep", hue: "orange" },
  chipmunk: { icon: "char-chipmunk", hue: "yellow" },
  giant: { icon: "char-giant", hue: "orange" },
  demon: { icon: "char-demon", hue: "red" },
  alien: { icon: "char-alien", hue: "green" },
  ghost: { icon: "char-ghost", hue: "blue" },
  robot: { icon: "char-robot", hue: "purple" },
  child: { icon: "char-child", hue: "yellow" },
  elder: { icon: "char-elder", hue: "orange" },
  radio: { icon: "char-radio", hue: "red" },
  megaphone: { icon: "char-megaphone", hue: "blue" },
  synth: { icon: "char-synth", hue: "green" },
  tuned: { icon: "char-tuned", hue: "purple" },
};

const FALLBACK_VISUAL: CharacterVisual = { icon: "wand", hue: "accent" };

export function characterVisual(id: string): CharacterVisual {
  return CHARACTER_VISUALS[id] ?? FALLBACK_VISUAL;
}

const USER_HUES: Hue[] = ["yellow", "blue", "purple", "green", "red", "orange"];
const USER_ICON: IconName = "wand";

/** `position` is the entry's index among the user characters, used for the colour rotation. */
export function characterEntryVisual(entry: CharacterEntry, position = 0): CharacterVisual {
  if (entry.kind === "factory") return characterVisual(entry.id);
  return { icon: USER_ICON, hue: USER_HUES[position % USER_HUES.length] };
}

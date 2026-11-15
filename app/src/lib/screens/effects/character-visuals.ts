// Visual identity (icon and theme hue) for each factory character voice and clean state.
import type { Hue, IconName } from "$lib/ui";

export interface CharacterVisual {
  icon: IconName;
  hue: Hue;
}

const CHARACTER_VISUALS: Record<string, CharacterVisual> = {
  none: { icon: "char-none", hue: "neutral" },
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
};

const FALLBACK_VISUAL: CharacterVisual = { icon: "wand", hue: "accent" };

export function characterVisual(id: string): CharacterVisual {
  return CHARACTER_VISUALS[id] ?? FALLBACK_VISUAL;
}

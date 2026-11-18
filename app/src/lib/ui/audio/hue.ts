// Hue handling shared by every audio control.
//
// Components never hard-code a colour: they set four local custom properties
// (--h, --h-deep, --h-soft, --on-h) that alias the token family of the chosen
// hue, then style themselves with those.

export type Hue = "accent" | "red" | "orange" | "yellow" | "green" | "blue" | "purple";

export const HUES: readonly Hue[] = ["accent", "red", "orange", "yellow", "green", "blue", "purple"];

/** Inline style that exposes a hue's token family as --h / --h-deep / --h-soft / --on-h. */
export function hueVars(hue: Hue): string {
  return `--h:var(--${hue});--h-deep:var(--${hue}-deep);--h-soft:var(--${hue}-soft);--on-h:var(--on-${hue})`;
}

/** Combines the hue variables with a caller-supplied `style` attribute. */
export function withHue(hue: Hue, style?: string | null): string {
  return style ? `${hueVars(hue)};${style}` : hueVars(hue);
}

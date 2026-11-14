// Maps a hue name to the four-role custom properties the components consume
// (--c, --c-deep, --c-soft, --on-c), so any hue, semantic colour or neutral works.

export const HUES = [
  "accent",
  "red",
  "orange",
  "yellow",
  "green",
  "blue",
  "purple",
  "ok",
  "warn",
  "danger",
  "info",
] as const;

export type Hue = (typeof HUES)[number] | "neutral" | "ink";

const NEUTRAL_STYLE =
  "--c: var(--surface-2); --c-deep: var(--shadow-color); --c-soft: var(--surface); --on-c: var(--ink);";
const INK_STYLE =
  "--c: var(--sunken); --c-deep: var(--shadow-color); --c-soft: var(--sunken-2); --on-c: var(--on-sunken);";

export function hueStyle(hue: Hue): string {
  if (hue === "neutral") return NEUTRAL_STYLE;
  if (hue === "ink") return INK_STYLE;
  return `--c: var(--${hue}); --c-deep: var(--${hue}-deep); --c-soft: var(--${hue}-soft); --on-c: var(--on-${hue});`;
}

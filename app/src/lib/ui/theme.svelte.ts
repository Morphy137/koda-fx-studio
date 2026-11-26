// Appearance store: theme, accent (a built-in hue or a custom colour) and motion preference.
// It writes `data-theme`, `data-accent` and `data-motion` on <html> and never touches
// storage; a caller persists it through `onAppearanceChange` and restores it with
// `setAppearance`. Localise names with the keys `ui.theme.<id>`, `ui.accent.<id>`
// and `ui.motion.<id>`.

export const THEMES = ["retro-cream", "midnight-mod", "mint-soda", "sunset-tape", "mono-ink"] as const;
export const ACCENTS = ["orange", "red", "yellow", "green", "blue", "purple"] as const;
/** Accent value that takes its colour from `Appearance.customAccent` instead of a built-in hue. */
export const CUSTOM_ACCENT = "custom";
export const MOTION_PREFERENCES = ["system", "full", "reduced"] as const;

export type ThemeId = (typeof THEMES)[number];
export type AccentId = (typeof ACCENTS)[number] | typeof CUSTOM_ACCENT;
export type MotionPreference = (typeof MOTION_PREFERENCES)[number];

export interface Appearance {
  theme: ThemeId;
  accent: AccentId;
  /** `#rrggbb` colour used when `accent` is "custom". */
  customAccent: string;
  motion: MotionPreference;
}

const HEX_COLOR = /^#[0-9a-f]{6}$/i;
/** Accent text stays light (the owner's rule for coloured fills) unless a custom accent is almost white. */
const DARK_TEXT_LUMINANCE = 0.45;
const LIGHT_TEXT_TOKEN = "var(--on-sunken)";
const DARK_TEXT_TOKEN = "var(--sunken)";

export const DEFAULT_APPEARANCE: Readonly<Appearance> = {
  theme: "retro-cream",
  accent: "orange",
  customAccent: "#8a5cf6",
  motion: "system",
};

const state = $state<Appearance>({ ...DEFAULT_APPEARANCE });
const listeners = new Set<(appearance: Appearance) => void>();

/** Reactive view: `appearance.theme` re-runs effects and deriveds when it changes. */
export const appearance: Readonly<Appearance> = {
  get theme() {
    return state.theme;
  },
  get accent() {
    return state.accent;
  },
  get customAccent() {
    return state.customAccent;
  },
  get motion() {
    return state.motion;
  },
};

export function isHexColor(value: unknown): value is string {
  return typeof value === "string" && HEX_COLOR.test(value);
}

function channelLuminance(channel: number): number {
  const unit = channel / 255;
  return unit <= 0.03928 ? unit / 12.92 : ((unit + 0.055) / 1.055) ** 2.4;
}

/** WCAG relative luminance of a `#rrggbb` colour, 0 (black) to 1 (white). */
export function relativeLuminance(hex: string): number {
  const [r, g, b] = [1, 3, 5].map((start) => channelLuminance(parseInt(hex.slice(start, start + 2), 16)));
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

/** Text token that stays readable on the given accent fill. */
export function onAccentToken(hex: string): string {
  return relativeLuminance(hex) > DARK_TEXT_LUMINANCE ? DARK_TEXT_TOKEN : LIGHT_TEXT_TOKEN;
}

function isMember<T extends string>(list: readonly T[], value: unknown): value is T {
  return typeof value === "string" && (list as readonly string[]).includes(value);
}

function writeRootAttributes(root: HTMLElement): void {
  root.dataset.theme = state.theme;
  root.dataset.accent = state.accent;
  // tokens.css derives the deep and soft roles of the "custom" accent from these two values.
  root.style.setProperty("--accent-custom", state.customAccent);
  root.style.setProperty("--accent-custom-on", onAccentToken(state.customAccent));
  // "system" removes the attribute so the OS preference decides (see tokens.css).
  if (state.motion === "system") delete root.dataset.motion;
  else root.dataset.motion = state.motion;
}

function writeAttributes(previous: Appearance | null, fade = true): void {
  if (typeof document === "undefined") return;
  const root = document.documentElement;
  const coloursChange =
    previous !== null && (previous.theme !== state.theme || previous.accent !== state.accent);
  const canCrossFade = typeof document.startViewTransition === "function" && !document.hidden;
  if (!fade || !coloursChange || state.motion === "reduced" || !canCrossFade) {
    writeRootAttributes(root);
    return;
  }
  // One cross-fade of the whole window (see base.css): fills, hard shadows and text change in
  // the same frames. Per-element transitions let shadows and inherited colours lag behind.
  document.startViewTransition(() => writeRootAttributes(root));
}

export function getAppearance(): Appearance {
  return { theme: state.theme, accent: state.accent, customAccent: state.customAccent, motion: state.motion };
}

export interface SetAppearanceOptions {
  /** Cross-fade a theme or accent change. Pass false when restoring saved preferences. */
  fade?: boolean;
}

/** Applies the given fields (unknown values are ignored) and notifies listeners once. */
export function setAppearance(partial: Partial<Appearance>, options: SetAppearanceOptions = {}): void {
  const previous = getAppearance();
  if (isMember(THEMES, partial.theme)) state.theme = partial.theme;
  if (partial.accent === CUSTOM_ACCENT || isMember(ACCENTS, partial.accent)) state.accent = partial.accent;
  if (isHexColor(partial.customAccent)) state.customAccent = partial.customAccent.toLowerCase();
  if (isMember(MOTION_PREFERENCES, partial.motion)) state.motion = partial.motion;
  writeAttributes(previous, options.fade ?? true);
  const next = getAppearance();
  const changed =
    previous.theme !== next.theme ||
    previous.accent !== next.accent ||
    previous.customAccent !== next.customAccent ||
    previous.motion !== next.motion;
  if (changed) for (const listener of listeners) listener(next);
}

/** Writes the current attributes without a fade; call once at start-up. */
export function applyAppearance(): void {
  writeAttributes(null);
}

/** Subscribes to changes (for persistence). Returns an unsubscribe function. */
export function onAppearanceChange(listener: (appearance: Appearance) => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

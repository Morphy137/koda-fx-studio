// Appearance store: theme, accent and motion preference.
// It writes `data-theme`, `data-accent` and `data-motion` on <html> and never touches
// storage; a caller persists it through `onAppearanceChange` and restores it with
// `setAppearance`. Localise names with the keys `ui.theme.<id>`, `ui.accent.<id>`
// and `ui.motion.<id>`.

export const THEMES = ["retro-cream", "midnight-mod", "mint-soda", "sunset-tape", "mono-ink"] as const;
export const ACCENTS = ["orange", "red", "yellow", "green", "blue", "purple"] as const;
export const MOTION_PREFERENCES = ["system", "full", "reduced"] as const;

export type ThemeId = (typeof THEMES)[number];
export type AccentId = (typeof ACCENTS)[number];
export type MotionPreference = (typeof MOTION_PREFERENCES)[number];

export interface Appearance {
  theme: ThemeId;
  accent: AccentId;
  motion: MotionPreference;
}

export const DEFAULT_APPEARANCE: Readonly<Appearance> = {
  theme: "retro-cream",
  accent: "orange",
  motion: "system",
};

/** How long the colour cross-fade attribute stays on <html> after a theme change. */
const SWITCH_FADE_MS = 480;
const SWITCHING_ATTRIBUTE = "data-theme-switching";

const state = $state<Appearance>({ ...DEFAULT_APPEARANCE });
const listeners = new Set<(appearance: Appearance) => void>();
let switchTimer: ReturnType<typeof setTimeout> | undefined;

/** Reactive view: `appearance.theme` re-runs effects and deriveds when it changes. */
export const appearance: Readonly<Appearance> = {
  get theme() {
    return state.theme;
  },
  get accent() {
    return state.accent;
  },
  get motion() {
    return state.motion;
  },
};

function isMember<T extends string>(list: readonly T[], value: unknown): value is T {
  return typeof value === "string" && (list as readonly string[]).includes(value);
}

function fadeColoursOnRoot(root: HTMLElement): void {
  root.setAttribute(SWITCHING_ATTRIBUTE, "");
  clearTimeout(switchTimer);
  switchTimer = setTimeout(() => root.removeAttribute(SWITCHING_ATTRIBUTE), SWITCH_FADE_MS);
}

function writeAttributes(previous: Appearance | null): void {
  if (typeof document === "undefined") return;
  const root = document.documentElement;
  const coloursChange =
    previous !== null && (previous.theme !== state.theme || previous.accent !== state.accent);
  if (coloursChange && state.motion !== "reduced") fadeColoursOnRoot(root);
  root.dataset.theme = state.theme;
  root.dataset.accent = state.accent;
  // "system" removes the attribute so the OS preference decides (see tokens.css).
  if (state.motion === "system") delete root.dataset.motion;
  else root.dataset.motion = state.motion;
}

export function getAppearance(): Appearance {
  return { theme: state.theme, accent: state.accent, motion: state.motion };
}

/** Applies the given fields (unknown values are ignored) and notifies listeners once. */
export function setAppearance(partial: Partial<Appearance>): void {
  const previous = getAppearance();
  if (isMember(THEMES, partial.theme)) state.theme = partial.theme;
  if (isMember(ACCENTS, partial.accent)) state.accent = partial.accent;
  if (isMember(MOTION_PREFERENCES, partial.motion)) state.motion = partial.motion;
  writeAttributes(previous);
  const next = getAppearance();
  const changed =
    previous.theme !== next.theme || previous.accent !== next.accent || previous.motion !== next.motion;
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

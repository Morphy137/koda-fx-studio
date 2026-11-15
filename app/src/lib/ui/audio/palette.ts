// Canvas colour palette read from the design tokens.
//
// Canvas code cannot use CSS variables directly, so the computed token values
// are copied into a plain object. `watchPalette` re-reads them whenever the
// theme or accent attribute on <html> changes, so canvases follow the theme.

import { HUES, type Hue } from "./hue";

export interface HuePalette {
  solid: string;
  deep: string;
  soft: string;
  on: string;
}

export interface Palette {
  bg: string;
  surface: string;
  sunken: string;
  sunken2: string;
  onSunken: string;
  onSunkenSoft: string;
  ink: string;
  inkSoft: string;
  track: string;
  trackOff: string;
  thumb: string;
  thumbDeep: string;
  ok: string;
  warn: string;
  danger: string;
  fontMono: string;
  hues: Record<Hue, HuePalette>;
}

const WATCHED_ATTRIBUTES = ["data-theme", "data-accent", "style"];

let cachedPalette: Palette | null = null;
let sharedObserver: MutationObserver | null = null;
const paletteListeners = new Set<(palette: Palette) => void>();

function readToken(style: CSSStyleDeclaration, name: string): string {
  return style.getPropertyValue(name).trim();
}

function readHue(style: CSSStyleDeclaration, hue: Hue): HuePalette {
  return {
    solid: readToken(style, `--${hue}`),
    deep: readToken(style, `--${hue}-deep`),
    soft: readToken(style, `--${hue}-soft`),
    on: readToken(style, `--on-${hue}`),
  };
}

function computeRootPalette(): Palette {
  const style = getComputedStyle(document.documentElement);
  const hues = {} as Record<Hue, HuePalette>;
  for (const hue of HUES) hues[hue] = readHue(style, hue);
  return {
    bg: readToken(style, "--bg"),
    surface: readToken(style, "--surface"),
    sunken: readToken(style, "--sunken"),
    sunken2: readToken(style, "--sunken-2"),
    onSunken: readToken(style, "--on-sunken"),
    onSunkenSoft: readToken(style, "--on-sunken-soft"),
    ink: readToken(style, "--ink"),
    inkSoft: readToken(style, "--ink-soft"),
    track: readToken(style, "--track"),
    trackOff: readToken(style, "--track-off"),
    thumb: readToken(style, "--thumb"),
    thumbDeep: readToken(style, "--thumb-deep"),
    ok: readToken(style, "--ok"),
    warn: readToken(style, "--warn"),
    danger: readToken(style, "--danger"),
    fontMono: readToken(style, "--font-mono"),
    hues,
  };
}

function ensureObserver(): void {
  if (sharedObserver || typeof MutationObserver === "undefined" || typeof document === "undefined") return;
  sharedObserver = new MutationObserver(() => {
    cachedPalette = computeRootPalette();
    for (const listener of paletteListeners) listener(cachedPalette);
  });
  sharedObserver.observe(document.documentElement, {
    attributes: true,
    attributeFilter: WATCHED_ATTRIBUTES,
  });
}

export function readPalette(_element?: Element): Palette {
  ensureObserver();
  cachedPalette ??= computeRootPalette();
  return cachedPalette;
}

/** Calls `onChange` with a fresh palette whenever the theme or accent changes. Returns a disposer. */
export function watchPalette(_element: Element, onChange: (palette: Palette) => void): () => void {
  ensureObserver();
  paletteListeners.add(onChange);
  return () => paletteListeners.delete(onChange);
}

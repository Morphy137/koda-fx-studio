// The equaliser's bands as the graph wants them: parameter ids by band, the backend kind to graph
// kind mapping, and a distinct colour per band. The backend stays the source of truth; these
// helpers only translate.
import { chain, numericValue } from "$lib/audio";
import type { EqBand, EqBandKind, Hue } from "$lib/ui/audio";

export const EQ_MODULE = "eq";

/** Backend filter kinds (`eq.bandN.kind`) and the graph kinds they are drawn as. */
const BACKEND_TO_GRAPH: Record<string, EqBandKind> = {
  peaking: "peak",
  low_shelf: "lowShelf",
  high_shelf: "highShelf",
  high_pass: "highPass",
  low_pass: "lowPass",
  notch: "notch",
  band_pass: "bandPass",
};
const FALLBACK_KIND: EqBandKind = "peak";

/**
 * One hue per band, in frequency order. The design system offers six distinct hues (its accent is
 * always one of them), so the last two bands repeat the first two, which sit far away on the graph.
 */
const BAND_HUES: readonly Hue[] = ["purple", "blue", "green", "yellow", "orange", "red"];

export function graphKind(backendKind: string): EqBandKind {
  return BACKEND_TO_GRAPH[backendKind] ?? FALLBACK_KIND;
}

export function bandHue(number: number): Hue {
  return BAND_HUES[(number - 1) % BAND_HUES.length];
}

export function bandKey(number: number): string {
  return `band${number}`;
}

/** The band number of a graph band id (`band3` is 3). */
export function bandNumberOf(id: string): number {
  return Number(id.replace(/^band/, ""));
}

export function bandParamId(number: number, name: string): string {
  return `${EQ_MODULE}.${bandKey(number)}.${name}`;
}

function floatValue(number: number, name: string): number {
  const id = bandParamId(number, name);
  return numericValue(chain.values[id], numericValue(chain.descriptor(id)?.default, 0));
}

/** The current state of one band, read from the chain values. */
export function readBand(number: number): EqBand {
  const kind = chain.values[bandParamId(number, "kind")];
  return {
    id: bandKey(number),
    kind: graphKind(typeof kind === "string" ? kind : ""),
    frequencyHz: floatValue(number, "frequency_hz"),
    gainDb: floatValue(number, "gain_db"),
    q: floatValue(number, "q"),
    enabled: chain.values[bandParamId(number, "enabled")] !== false,
    hue: bandHue(number),
  };
}

/** Puts the settings of one band back to their defaults (its on/off switch included). */
export function resetBand(number: number): void {
  const module = chain.modules.find((entry) => entry.id === EQ_MODULE);
  for (const descriptor of module?.params ?? []) {
    if (descriptor.group === bandKey(number)) chain.setParam(descriptor, descriptor.default);
  }
}

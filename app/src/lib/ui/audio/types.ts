// Types shared across the audio controls.

import type { Hue } from "./hue";

export interface FaderTick {
  value: number;
  /** Text next to the tick (supplied by the caller, for example a dB mark). */
  label?: string;
}

export type EqBandKind =
  | "peak"
  | "lowShelf"
  | "highShelf"
  | "highPass"
  | "lowPass"
  | "notch"
  | "bandPass";

export interface EqBand {
  id: string;
  kind: EqBandKind;
  frequencyHz: number;
  gainDb: number;
  q: number;
  enabled: boolean;
  hue?: Hue;
}

/** Fields an EqGraph interaction can change. */
export type EqBandPatch = Partial<Pick<EqBand, "frequencyHz" | "gainDb" | "q">>;

export interface EqCurve {
  /** Evaluation frequencies. When omitted the values are assumed log-spaced across the graph range. */
  frequenciesHz?: ArrayLike<number>;
  gainsDb: ArrayLike<number>;
}

export interface SortableItem {
  id: string;
  /** Fixed items cannot be dragged and stay at the start or end of the strip. */
  fixed?: boolean;
}

export type SortableAnnouncement =
  | { type: "pickup" | "move" | "drop" | "cancel"; id: string; position: number; total: number };

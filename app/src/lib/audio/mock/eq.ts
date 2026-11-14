// Equaliser maths of the simulated backend: turns the parameter values into the bands the design
// system's `eqResponseDb` understands, so `audio_eq_response` and the output spectrum follow the
// equaliser settings.
import { eqResponseDb } from "$lib/ui/audio/eqMath";
import type { EqBand, EqBandKind } from "$lib/ui/audio/types";

const BAND_COUNT = 8;

const KIND_BY_ID: Record<string, EqBandKind> = {
  low_pass: "lowPass",
  high_pass: "highPass",
  band_pass: "bandPass",
  notch: "notch",
  peaking: "peak",
  low_shelf: "lowShelf",
  high_shelf: "highShelf",
};

/** Reads parameter values by id. */
export interface ValueReader {
  value(id: string): number;
  flag(id: string): boolean;
  choice(id: string): string;
}

export function bandsFrom(reader: ValueReader): EqBand[] {
  return Array.from({ length: BAND_COUNT }, (_, index) => {
    const prefix = `eq.band${index + 1}`;
    return {
      id: prefix,
      kind: KIND_BY_ID[reader.choice(`${prefix}.kind`)] ?? "peak",
      frequencyHz: reader.value(`${prefix}.frequency_hz`),
      gainDb: reader.value(`${prefix}.gain_db`),
      q: reader.value(`${prefix}.q`),
      enabled: reader.flag(`${prefix}.enabled`),
    };
  });
}

/** Summed response of the bands in dB at each frequency. */
export function responseDb(bands: EqBand[], frequenciesHz: number[]): number[] {
  return Array.from(eqResponseDb(bands, frequenciesHz, new Float64Array(frequenciesHz.length)));
}

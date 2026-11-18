// The equaliser's true response, fetched from the backend. Requests are coalesced: a burst of
// changes (a drag, a wheel turn) produces one fetch after things settle, never more than one is
// in flight, and the graph is told the data is stale meanwhile so it keeps using its own
// approximation instead of flashing an outdated curve.
import { chain } from "$lib/audio";
import { logFrequencies, type EqCurve } from "$lib/ui/audio";

const CURVE_POINTS = 192;
const MIN_HZ = 20;
const MAX_HZ = 20_000;
/** Quiet time after the last change before asking, long enough for the throttled writes to land. */
const SETTLE_MS = 120;

export const RESPONSE_FREQUENCIES: number[] = Array.from(logFrequencies(MIN_HZ, MAX_HZ, CURVE_POINTS));

export class EqResponse {
  #curve = $state.raw<EqCurve | null>(null);
  #stale = $state(true);
  #timer: ReturnType<typeof setTimeout> | undefined;
  #inFlight = false;
  #dirty = false;
  /** Counts requests, so a fetch can tell whether something changed while it was waiting. */
  #version = 0;
  #disposed = false;

  /** The response, or null while it is out of date (use the local approximation then). */
  get curve(): EqCurve | null {
    return this.#stale ? null : this.#curve;
  }

  /** Something may have changed: refresh once things settle. */
  request(): void {
    this.#version += 1;
    this.#stale = true;
    clearTimeout(this.#timer);
    this.#timer = setTimeout(() => void this.#fetch(), SETTLE_MS);
  }

  dispose(): void {
    this.#disposed = true;
    clearTimeout(this.#timer);
  }

  async #fetch(): Promise<void> {
    if (this.#inFlight) {
      this.#dirty = true;
      return;
    }
    this.#inFlight = true;
    do {
      this.#dirty = false;
      const version = this.#version;
      const gainsDb = await chain.eqResponse(RESPONSE_FREQUENCIES);
      if (this.#disposed) break;
      if (gainsDb.length === RESPONSE_FREQUENCIES.length) {
        this.#curve = { frequenciesHz: RESPONSE_FREQUENCIES, gainsDb };
        this.#stale = version !== this.#version;
      }
    } while (this.#dirty && !this.#disposed);
    this.#inFlight = false;
  }
}

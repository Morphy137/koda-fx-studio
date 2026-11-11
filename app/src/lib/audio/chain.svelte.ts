// Svelte 5 runes store for the voice chain: parameter descriptors, their current values, the
// presets and the equaliser curve. Controls are driven by these values, never by the 30 Hz
// snapshots, so dragging a slider is never overwritten by a snapshot.
import { audioApi } from "./api";
import {
  groupByModule,
  isFloat,
  type ModuleView,
  type ParamDescriptor,
  type ParamValue,
  type ParamValues,
} from "./params";
import { createThrottle, SLIDER_SEND_INTERVAL_MS } from "./throttle";

/** Parameters whose change redraws the equaliser curve. */
const EQ_PARAM_PREFIX = "eq.";

/** Runs a backend call, recording its failure; resolves true on success. */
export type Guard = (action: () => Promise<unknown>) => Promise<boolean>;

export class ChainStore {
  descriptors = $state<ParamDescriptor[]>([]);
  values = $state<Record<string, ParamValue>>({});
  /** Preset the values still match; null after a manual change. */
  preset = $state<string | null>(null);
  presets = $state<string[]>([]);
  /** Incremented whenever the equaliser settings may have changed on the backend. */
  eqRevision = $state(0);

  modules = $derived<ModuleView[]>(groupByModule(this.descriptors));
  loaded = $derived(this.descriptors.length > 0);

  #guard: Guard;
  #throttles = new Map<string, (value: ParamValue) => void>();

  constructor(guard: Guard) {
    this.#guard = guard;
  }

  /** Loads descriptors, presets and values. */
  async init(): Promise<void> {
    await this.#guard(async () => {
      const [descriptors, presets] = await Promise.all([
        audioApi.describeParams(),
        audioApi.listPresets(),
      ]);
      this.descriptors = descriptors;
      this.presets = presets;
    });
    await this.refresh();
  }

  async refresh(): Promise<void> {
    await this.#guard(async () => {
      this.acceptValues(await audioApi.paramValues());
    });
  }

  /** Replaces every value, e.g. after a preset or an `audio://params` event. */
  acceptValues(update: ParamValues): void {
    this.values = { ...update.values };
    this.preset = update.preset;
    this.eqRevision += 1;
  }

  descriptor(id: string): ParamDescriptor | undefined {
    return this.descriptors.find((descriptor) => descriptor.id === id);
  }

  /** Shows the value at once and sends it to the backend (floats are throttled). */
  setParam(descriptor: ParamDescriptor, value: ParamValue): void {
    this.values[descriptor.id] = value;
    this.preset = null;
    if (isFloat(descriptor)) {
      this.#throttleFor(descriptor.id)(value);
      return;
    }
    void this.#send(descriptor.id, value);
  }

  async applyPreset(id: string): Promise<void> {
    await this.#guard(async () => {
      this.acceptValues(await audioApi.applyPreset(id));
    });
  }

  /** Starts or finishes the gate's "learn silence" run. */
  async gateLearn(learning: boolean): Promise<void> {
    await this.#guard(() => audioApi.gateLearn(learning));
  }

  /** The equaliser response in dB at each frequency (hertz); empty on failure. */
  async eqResponse(frequencies: number[]): Promise<number[]> {
    let response: number[] = [];
    await this.#guard(async () => {
      response = await audioApi.eqResponse(frequencies);
    });
    return response;
  }

  #throttleFor(id: string): (value: ParamValue) => void {
    let throttled = this.#throttles.get(id);
    if (!throttled) {
      throttled = createThrottle((value: ParamValue) => this.#send(id, value), SLIDER_SEND_INTERVAL_MS);
      this.#throttles.set(id, throttled);
    }
    return throttled;
  }

  async #send(id: string, value: ParamValue): Promise<void> {
    const succeeded = await this.#guard(() => audioApi.setParam(id, value));
    if (!succeeded) {
      await this.refresh();
      return;
    }
    if (id.startsWith(EQ_PARAM_PREFIX)) this.eqRevision += 1;
  }
}

// Impulse-response store: the four slots of the convolution reverb and what each holds.
//
// Reading: `impulseResponses.slots` (slot order). Importing opens the native file dialog in the
// backend; a refused file is reported as a toast and leaves the slot as it was.
import { t } from "$lib/i18n/index.svelte";
import { toast } from "$lib/ui/toast/toast.svelte";
import { impulseResponseApi } from "./api";
import { attempt, reportError } from "./errors";
import type { ImpulseResponseInfo } from "./types";

export class ImpulseResponseStore {
  slots = $state.raw<ImpulseResponseInfo[]>([]);
  /** The slot being imported, while the dialog or the decoding is busy. */
  busySlot = $state<string | null>(null);
  loaded = $state(false);

  async init(): Promise<void> {
    await this.refresh();
  }

  dispose(): void {}

  find(id: string): ImpulseResponseInfo | undefined {
    return this.slots.find((slot) => slot.id === id);
  }

  async refresh(): Promise<void> {
    const result = await attempt(() => impulseResponseApi.list());
    if (result.ok) this.slots = result.value;
    this.loaded = true;
  }

  /** Lets the user pick a file for `slot`. True when a file was imported. */
  async importInto(slot: string): Promise<boolean> {
    this.busySlot = slot;
    try {
      const result = await attempt(() => impulseResponseApi.importFile(slot));
      if (!result.ok) {
        reportError(result.error);
        return false;
      }
      if (result.value === null) return false;
      this.#accept(result.value);
      toast.ok(t("fx.ir_reverb.loaded", { name: result.value.name ?? slot }));
      return true;
    } finally {
      this.busySlot = null;
    }
  }

  async remove(slot: string): Promise<void> {
    const result = await attempt(() => impulseResponseApi.remove(slot));
    if (!result.ok) {
      reportError(result.error);
      return;
    }
    await this.refresh();
  }

  #accept(info: ImpulseResponseInfo): void {
    this.slots = this.slots.map((slot) => (slot.id === info.id ? info : slot));
  }
}

export const impulseResponses = new ImpulseResponseStore();

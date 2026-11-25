// Impulse-response store: the user's dynamic library of impulse responses for convolution reverb.
//
// Reading: `impulseResponses.items` (insertion order). Adding and replacing open the native file
// dialog in the backend; a refused file is reported as a toast and leaves the library as it was.
import { t } from "$lib/i18n/index.svelte";
import { toast } from "$lib/ui/toast/toast.svelte";
import { impulseResponseApi } from "./api";
import { attempt, reportError } from "./errors";
import type { ImpulseResponseInfo } from "./types";

export class ImpulseResponseStore {
  items = $state.raw<ImpulseResponseInfo[]>([]);
  /** True while a file dialog or import/remove request is in flight. */
  busy = $state(false);
  loaded = $state(false);

  async init(): Promise<void> {
    await this.refresh();
  }

  dispose(): void {}

  find(id: string): ImpulseResponseInfo | undefined {
    return this.items.find((item) => item.id === id);
  }

  async refresh(): Promise<void> {
    const result = await attempt(() => impulseResponseApi.list());
    if (result.ok) this.items = result.value;
    this.loaded = true;
  }

  /** Lets the user pick an audio file to append to the library. Null when cancelled or refused. */
  async add(): Promise<ImpulseResponseInfo | null> {
    if (this.busy) return null;
    this.busy = true;
    try {
      const result = await attempt(() => impulseResponseApi.add());
      if (!result.ok) {
        reportError(result.error);
        return null;
      }
      const added = result.value;
      if (added === null) return null;
      const exists = this.items.some((item) => item.id === added.id);
      this.items = exists
        ? this.items.map((item) => (item.id === added.id ? added : item))
        : [...this.items, added];
      toast.ok(t("fx.ir_reverb.loaded", { name: added.name }));
      return added;
    } finally {
      this.busy = false;
    }
  }

  /** Lets the user pick a file to replace `id` in place. Null when cancelled or refused. */
  async replace(id: string): Promise<ImpulseResponseInfo | null> {
    if (this.busy) return null;
    this.busy = true;
    try {
      const result = await attempt(() => impulseResponseApi.replace(id));
      if (!result.ok) {
        reportError(result.error);
        return null;
      }
      const updated = result.value;
      if (updated === null) return null;
      this.items = this.items.map((item) => (item.id === id ? updated : item));
      toast.ok(t("fx.ir_reverb.loaded", { name: updated.name }));
      return updated;
    } finally {
      this.busy = false;
    }
  }

  /** Removes `id` from the library. Returns true when removed. */
  async remove(id: string): Promise<boolean> {
    if (this.busy) return false;
    this.busy = true;
    try {
      const result = await attempt(() => impulseResponseApi.remove(id));
      if (!result.ok) {
        reportError(result.error);
        return false;
      }
      this.items = this.items.filter((item) => item.id !== id);
      return true;
    } finally {
      this.busy = false;
    }
  }
}

export const impulseResponses = new ImpulseResponseStore();

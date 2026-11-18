// Presets store: the factory and user presets and the operations on them. The chain values that
// result from applying a preset live in `chain` (`chain.preset` is the active id); this store
// only owns the list. Operations that need the caller to show a field error (`save`, `rename`)
// return a `Result`; the others report failures as toasts and resolve with a plain value.
import { audioApi, onParams } from "./api";
import type { UnlistenFn } from "./backend";
import { chain } from "./chain.svelte";
import { attempt, guarded, reportError, type Result } from "./errors";
import { preferences } from "./prefs.svelte";
import type { PresetEntry } from "./types";

export class PresetStore {
  /** Factory presets first, then the user's. */
  entries = $state.raw<PresetEntry[]>([]);

  factory = $derived(this.entries.filter((entry) => entry.kind === "factory"));
  user = $derived(this.entries.filter((entry) => entry.kind === "user"));

  #unlisten: UnlistenFn | null = null;
  #disposed = false;

  async init(): Promise<void> {
    this.#disposed = false;
    // A preset saved, deleted or imported anywhere (tray included) raises a params event.
    const unlisten = await onParams(() => void this.refresh());
    if (this.#disposed) {
      unlisten();
      return;
    }
    this.#unlisten = unlisten;
    await this.refresh();
  }

  dispose(): void {
    this.#disposed = true;
    this.#unlisten?.();
    this.#unlisten = null;
  }

  async refresh(): Promise<void> {
    const entries = await guarded(() => audioApi.presetsList());
    if (entries) this.entries = entries;
  }

  find(id: string): PresetEntry | undefined {
    return this.entries.find((entry) => entry.id === id);
  }

  apply(id: string): Promise<boolean> {
    return chain.applyPreset(id);
  }

  /** Saves the current chain as a new user preset. */
  async save(name: string): Promise<Result<PresetEntry>> {
    const result = await attempt(() => audioApi.presetSave(name));
    if (result.ok) await this.#settle();
    return result;
  }

  async rename(id: string, name: string): Promise<Result<PresetEntry>> {
    const result = await attempt(() => audioApi.presetRename(id, name));
    if (result.ok) {
      preferences.renameCard("preset", id, result.value.id);
      await this.#settle();
    }
    return result;
  }

  /** Replaces a preset (a built-in becomes an override) with the current chain. */
  async overwrite(id: string): Promise<boolean> {
    const entry = await guarded(() => audioApi.presetOverwrite(id));
    if (!entry) return false;
    await this.#settle();
    return true;
  }

  async remove(id: string): Promise<boolean> {
    const result = await attempt(() => audioApi.presetDelete(id));
    if (!result.ok) {
      reportError(result.error);
      return false;
    }
    preferences.forgetCard("preset", id);
    await this.#settle();
    return true;
  }

  /** Brings back deleted built-ins and drops every override; user presets stay. */
  async restoreFactory(): Promise<boolean> {
    const restored = await chain.restoreFactoryPresets();
    if (!restored) return false;
    preferences.resetBuiltInCards("preset");
    await this.#settle();
    return true;
  }

  /** Opens the native save dialog; the saved path, or null when cancelled. */
  async export(id: string): Promise<string | null> {
    return (await guarded(() => audioApi.presetExport(id))) ?? null;
  }

  /** Opens the native open dialog; the imported entry (not applied), or null when cancelled. */
  async import(): Promise<PresetEntry | null> {
    const entry = await guarded(() => audioApi.presetImport());
    if (entry) await this.#settle();
    return entry ?? null;
  }

  async #settle(): Promise<void> {
    await Promise.all([this.refresh(), chain.refresh()]);
  }
}

export const presets = new PresetStore();

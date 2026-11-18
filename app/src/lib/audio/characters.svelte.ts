// Characters store: the factory and user voice characters and the operations on them. The `fx_*`
// values that result from applying one live in `chain` (`chain.activeCharacter` is the active id);
// this store only owns the list. Operations that need the caller to show a field error (`save`,
// `rename`) return a `Result`; `remove` reports failures as a toast and resolves with a boolean.
import { audioApi, onParams } from "./api";
import type { UnlistenFn } from "./backend";
import { chain } from "./chain.svelte";
import { attempt, guarded, reportError, type Result } from "./errors";
import { preferences } from "./prefs.svelte";
import type { CharacterEntry } from "./types";

export class CharacterStore {
  /** The visible built-in characters first, then the user's by name. */
  entries = $state.raw<CharacterEntry[]>([]);

  user = $derived(this.entries.filter((entry) => entry.kind === "user"));

  #unlisten: UnlistenFn | null = null;
  #disposed = false;

  async init(): Promise<void> {
    this.#disposed = false;
    // A character saved or deleted anywhere raises a params event, like a changed preset.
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
    const entries = await guarded(() => audioApi.listCharacters());
    if (entries) this.entries = entries;
  }

  find(id: string): CharacterEntry | undefined {
    return this.entries.find((entry) => entry.id === id);
  }

  apply(id: string): Promise<boolean> {
    return chain.applyCharacter(id);
  }

  /** Saves the current `fx_*` values as a new user character and makes it the active one. */
  async save(name: string): Promise<Result<CharacterEntry>> {
    const result = await attempt(() => audioApi.characterSave(name));
    if (result.ok) await this.#settle();
    return result;
  }

  async rename(id: string, name: string): Promise<Result<CharacterEntry>> {
    const result = await attempt(() => audioApi.characterRename(id, name));
    if (result.ok) {
      preferences.renameCard("voice", id, result.value.id);
      await this.#settle();
    }
    return result;
  }

  /** Deletes a character (a built-in is hidden); the clean voice takes over if it was active. */
  async remove(id: string): Promise<boolean> {
    const result = await attempt(() => audioApi.characterDelete(id));
    if (!result.ok) {
      reportError(result.error);
      return false;
    }
    chain.acceptValues(result.value);
    preferences.forgetCard("voice", id);
    await this.#settle();
    return true;
  }

  /** Brings back deleted built-ins and drops every override; user characters stay. */
  async restoreFactory(): Promise<boolean> {
    const result = await attempt(() => audioApi.charactersRestoreFactory());
    if (!result.ok) {
      reportError(result.error);
      return false;
    }
    chain.acceptValues(result.value);
    await this.#settle();
    return true;
  }

  async #settle(): Promise<void> {
    await Promise.all([this.refresh(), chain.refresh()]);
  }
}

export const characters = new CharacterStore();

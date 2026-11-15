// Which module the Voice screen shows. A module id in the URL hash (`/voice#compressor`) selects
// it on arrival; the selection is then kept for the session, and changing it rewrites the hash in
// place (shallow routing), so history and scroll position stay untouched. SvelteKit does not
// report such a rewrite through `page.url`, so the selection is held here rather than read back
// from the hash.
import { untrack } from "svelte";
import { replaceState } from "$app/navigation";
import { page } from "$app/state";
import { DEFAULT_MODULE, isModuleId } from "./modules";

export class VoiceSelection {
  moduleId = $state(DEFAULT_MODULE);
  /** Whether each module's Advanced section is open; kept across module switches. */
  advancedOpen = $state<Record<string, boolean>>({});
  /**
   * Modules kept on screen although switched off: one just added or just switched off stays
   * visible until it is removed, a preset is applied or the user leaves the screen.
   */
  pinned = $state<string[]>([]);
  /** Spoken to screen readers after an add or a removal. */
  liveMessage = $state("");
  #lastPreset: string | null | undefined = undefined;

  /** Follows a module id that arrived in the URL hash; anything else is ignored. */
  adoptHash(hash: string): void {
    const id = hash.replace(/^#/, "");
    if (!isModuleId(id)) return;
    // Called from an effect that must follow the hash only, not the pins it adds.
    untrack(() => this.pin(id));
    this.moduleId = id;
  }

  pin(moduleId: string): void {
    if (!this.pinned.includes(moduleId)) this.pinned = [...this.pinned, moduleId];
  }

  unpin(moduleId: string): void {
    this.pinned = this.pinned.filter((id) => id !== moduleId);
  }

  clearPins(): void {
    this.pinned = [];
  }

  /** Applying a preset shows exactly the modules it enables, so pins end when a new preset arrives. */
  syncPreset(preset: string | null): void {
    const arrived = this.#lastPreset !== undefined && preset !== null && preset !== this.#lastPreset;
    if (arrived) this.clearPins();
    this.#lastPreset = preset;
  }

  /** The user left the screen: pins end and the next visit starts watching presets afresh. */
  leave(): void {
    this.clearPins();
    this.#lastPreset = undefined;
  }

  /** Selects a module and mirrors it into the URL hash. */
  select(moduleId: string): void {
    if (!isModuleId(moduleId) || moduleId === this.moduleId) return;
    this.moduleId = moduleId;
    replaceState(`#${moduleId}`, page.state);
  }
}

export const selection = new VoiceSelection();

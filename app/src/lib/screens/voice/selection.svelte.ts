// Which module the Voice screen shows. A module id in the URL hash (`/voice#compressor`) selects
// it on arrival; the selection is then kept for the session, and changing it rewrites the hash in
// place (shallow routing), so history and scroll position stay untouched. SvelteKit does not
// report such a rewrite through `page.url`, so the selection is held here rather than read back
// from the hash.
import { replaceState } from "$app/navigation";
import { page } from "$app/state";
import { DEFAULT_MODULE, isModuleId } from "./modules";

export class VoiceSelection {
  moduleId = $state(DEFAULT_MODULE);
  /** Whether each module's Advanced section is open; kept across module switches. */
  advancedOpen = $state<Record<string, boolean>>({});

  /** Follows a module id that arrived in the URL hash; anything else is ignored. */
  adoptHash(hash: string): void {
    const id = hash.replace(/^#/, "");
    if (isModuleId(id)) this.moduleId = id;
  }

  /** Selects a module and mirrors it into the URL hash. */
  select(moduleId: string): void {
    if (!isModuleId(moduleId) || moduleId === this.moduleId) return;
    this.moduleId = moduleId;
    replaceState(`#${moduleId}`, page.state);
  }
}

export const selection = new VoiceSelection();

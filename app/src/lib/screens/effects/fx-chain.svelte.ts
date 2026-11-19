// Which effect modules the FX chain shows and which one is expanded in the editor. A module is
// shown while it is enabled, and stays shown when its switch is only turned off (a temporary bypass).
// Applying, reverting or switching a voice starts over from the modules that voice uses; adding shows
// and opens a module, removing hides and disables it.
import { untrack } from "svelte";
import { chain, type ModuleView } from "$lib/audio";

class FxChainView {
  #shown = $state.raw<ReadonlySet<string>>(new Set());
  #revision = -1;
  selectedId = $state<string | null>(null);

  isShown(moduleId: string): boolean {
    return this.#shown.has(moduleId);
  }

  /** Toggles the module editor open or closed. */
  select(moduleId: string): void {
    this.selectedId = this.selectedId === moduleId ? null : moduleId;
  }

  close(): void {
    this.selectedId = null;
  }

  /** Keeps the shown set in step with the voice: call from an effect with the enabled module ids. */
  sync(enabledIds: readonly string[], voiceRevision: number): void {
    untrack(() => {
      if (voiceRevision !== this.#revision) {
        this.#revision = voiceRevision;
        this.#shown = new Set(enabledIds);
        if (this.selectedId !== null && !this.#shown.has(this.selectedId)) {
          this.selectedId = null;
        }
        return;
      }
      const missing = enabledIds.filter((id) => !this.#shown.has(id));
      if (missing.length > 0) this.#shown = new Set([...this.#shown, ...missing]);
    });
  }

  /** Enables the module with its default values, shows its tile and opens its editor. */
  add(module: ModuleView): void {
    for (const descriptor of module.params) chain.setParam(descriptor, descriptor.default);
    chain.setModuleEnabled(module.id, true);
    this.#shown = new Set([...this.#shown, module.id]);
    this.selectedId = module.id;
  }

  /** Disables the module, hides its tile and closes its editor if it was open. */
  remove(moduleId: string): void {
    chain.setModuleEnabled(moduleId, false);
    const next = new Set(this.#shown);
    next.delete(moduleId);
    this.#shown = next;
    if (this.selectedId === moduleId) this.selectedId = null;
  }
}

export const fxChainView = new FxChainView();

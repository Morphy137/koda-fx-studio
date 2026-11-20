// Which effect modules the FX chain shows and which one is expanded in the editor. A module is
// shown while it is enabled, and stays shown when its switch is only turned off (a temporary bypass).
// Applying, reverting or switching a voice starts over from the modules that voice uses; adding shows
// and opens a module, removing hides and disables it.
import { untrack } from "svelte";
import {
  chain,
  ENABLED_PARAM_NAME,
  isFloat,
  type ModuleView,
  type ParamDescriptor,
} from "$lib/audio";

const FLOAT_TOLERANCE = 1e-4;

function isEnabledParam(descriptor: ParamDescriptor): boolean {
  return descriptor.group === null && descriptor.name === ENABLED_PARAM_NAME;
}

class FxChainView {
  #shown = $state.raw<ReadonlySet<string>>(new Set());
  #revision = -1;
  selectedId = $state<string | null>(null);
  auditionId = $state<string | null>(null);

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

  /**
   * Temporarily enables one unadded module in the backend for live audition without adding it
   * to the visible chain.
   */
  startAudition(moduleId: string): void {
    if (this.#shown.has(moduleId)) {
      if (this.auditionId !== null) this.stopAudition();
      return;
    }
    if (this.auditionId === moduleId) return;
    if (this.auditionId !== null) this.stopAudition();
    this.auditionId = moduleId;
    chain.setModuleEnabled(moduleId, true);
  }

  /** Ends any active audition and disables the auditioned module when it was not added. */
  stopAudition(): void {
    const id = this.auditionId;
    if (id === null) return;
    this.auditionId = null;
    if (!this.#shown.has(id)) {
      chain.setModuleEnabled(id, false);
    }
  }

  /** Keeps the shown set in step with the voice: call from an effect with the enabled module ids. */
  sync(enabledIds: readonly string[], voiceRevision: number): void {
    untrack(() => {
      if (voiceRevision !== this.#revision) {
        this.#revision = voiceRevision;
        this.auditionId = null;
        this.#shown = new Set(enabledIds);
        if (this.selectedId !== null && !this.#shown.has(this.selectedId)) {
          this.selectedId = null;
        }
        return;
      }
      const missing = enabledIds.filter((id) => id !== this.auditionId && !this.#shown.has(id));
      if (missing.length > 0) this.#shown = new Set([...this.#shown, ...missing]);
    });
  }

  /** Enables the module (resetting to defaults unless `keepParams` is set), shows its tile and opens its editor. */
  add(module: ModuleView, options?: { keepParams?: boolean }): void {
    if (options?.keepParams !== true) {
      this.resetModule(module);
    }
    if (this.auditionId === module.id) this.auditionId = null;
    chain.setModuleEnabled(module.id, true);
    this.#shown = new Set([...this.#shown, module.id]);
    this.selectedId = module.id;
  }

  /** Disables the module, resets its parameters, hides its tile and clears matching selection/audition. */
  remove(moduleId: string): void {
    if (this.auditionId === moduleId) this.auditionId = null;
    chain.setModuleEnabled(moduleId, false);
    const module = chain.fxModules.find((entry) => entry.id === moduleId);
    if (module) this.resetModule(module);
    const next = new Set(this.#shown);
    next.delete(moduleId);
    this.#shown = next;
    if (this.selectedId === moduleId) this.selectedId = null;
  }

  /** Resets every non-enabled parameter of `module` to its default value. */
  resetModule(module: ModuleView): void {
    for (const descriptor of module.params) {
      if (isEnabledParam(descriptor)) continue;
      chain.setParam(descriptor, descriptor.default);
    }
  }

  /** True when any non-enabled parameter of `module` differs from its default value. */
  isModuleModified(module: ModuleView): boolean {
    for (const descriptor of module.params) {
      if (isEnabledParam(descriptor)) continue;
      const current = chain.values[descriptor.id];
      if (current === undefined) continue;
      if (isFloat(descriptor) && typeof current === "number" && typeof descriptor.default === "number") {
        if (Math.abs(current - descriptor.default) > FLOAT_TOLERANCE) return true;
      } else if (current !== descriptor.default) {
        return true;
      }
    }
    return false;
  }
}

export const fxChainView = new FxChainView();

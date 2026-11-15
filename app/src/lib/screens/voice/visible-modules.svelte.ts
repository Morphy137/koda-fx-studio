// Which modules of the chain the Voice screen draws: the fixed ends, the mandatory ones, every
// enabled module and the ones pinned open (just added or just switched off). Reads reactive
// state, so it can be called from templates and deriveds.
import { chain } from "$lib/audio";
import { INPUT_MODULE, OUTPUT_MODULE, isFixedModule, isMandatoryModule } from "./modules";
import { selection } from "./selection.svelte";

export function isModuleShown(moduleId: string): boolean {
  if (isFixedModule(moduleId) || isMandatoryModule(moduleId)) return true;
  return chain.moduleEnabled(moduleId) !== false || selection.pinned.includes(moduleId);
}

/** The reorderable modules on screen, first to last. */
export function visibleOrder(): string[] {
  return chain.chainOrder.filter(isModuleShown);
}

/** The strip from input to output. */
export function visibleStrip(): string[] {
  return [INPUT_MODULE, ...visibleOrder(), OUTPUT_MODULE];
}

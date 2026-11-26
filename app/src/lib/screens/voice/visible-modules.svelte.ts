// Which modules of the chain the Voice screen draws: the fixed ends, every enabled module and the
// ones pinned open (just added or just switched off). Reads reactive
// state, so it can be called from templates and deriveds.
import { chain } from "$lib/audio";
import { ECHO_MODULE, INPUT_MODULE, OUTPUT_MODULE, isFixedModule } from "./modules";
import { selection } from "./selection.svelte";

export function isModuleShown(moduleId: string): boolean {
  if (isFixedModule(moduleId)) return true;
  return chain.moduleEnabled(moduleId) !== false || selection.pinned.includes(moduleId);
}

/** The reorderable modules on screen, first to last. */
export function visibleOrder(): string[] {
  return chain.chainOrder.filter(isModuleShown);
}

/** The strip from input to output. */
export function visibleStrip(): string[] {
  return [ECHO_MODULE, INPUT_MODULE, ...visibleOrder(), OUTPUT_MODULE];
}

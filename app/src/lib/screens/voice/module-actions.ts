// Actions on a whole module that the tile menu and the editor header share.
import { chain } from "$lib/audio";
import { isFixedModule } from "./modules";

const ENABLED_NAME = "enabled";

/** Puts every setting of a module back to its default; the on/off switch is left as it is. */
export function resetModule(moduleId: string): void {
  const module = chain.modules.find((entry) => entry.id === moduleId);
  if (!module) return;
  for (const descriptor of module.params) {
    if (descriptor.group === null && descriptor.name === ENABLED_NAME) continue;
    chain.setParam(descriptor, descriptor.default);
  }
}

/** Moves a reorderable module one place towards the start (-1) or the end (1) of the chain. */
export function moveModule(moduleId: string, direction: -1 | 1): void {
  if (isFixedModule(moduleId)) return;
  const order = [...chain.chainOrder];
  const from = order.indexOf(moduleId);
  const to = from + direction;
  if (from < 0 || to < 0 || to >= order.length) return;
  [order[from], order[to]] = [order[to], order[from]];
  void chain.setChainOrder(order);
}

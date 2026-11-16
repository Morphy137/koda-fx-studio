// Actions on a whole module that the tile menu and the editor header share.
import { chain, moduleLabel } from "$lib/audio";
import { t } from "$lib/i18n/index.svelte";
import { addFilterPanel } from "./add-filter.svelte";
import { toast } from "$lib/ui";
import { INPUT_MODULE, LIMITER_MODULE, isFixedModule, isRemovableModule, mergeVisibleOrder } from "./modules";
import { selection } from "./selection.svelte";
import { visibleOrder } from "./visible-modules.svelte";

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

/** Moves a reorderable module one place towards the start (-1) or the end (1) of the visible chain. */
export function moveModule(moduleId: string, direction: -1 | 1): void {
  if (isFixedModule(moduleId)) return;
  const visible = visibleOrder();
  const from = visible.indexOf(moduleId);
  const to = from + direction;
  if (from < 0 || to < 0 || to >= visible.length) return;
  [visible[from], visible[to]] = [visible[to], visible[from]];
  reorderVisible(visible);
}

/** Applies a new order of the visible modules; hidden ones keep their slots. */
export function reorderVisible(visible: string[]): void {
  void chain.setChainOrder(mergeVisibleOrder(chain.chainOrder, visible));
}

/** Non-blocking notice that the voice is no longer protected against clipping. */
function warnIfLimiter(moduleId: string): void {
  if (moduleId === LIMITER_MODULE) toast.warn(t("voice.add.limiter_off_warning"));
}

/** The on/off switch as the Voice screen uses it: a module switched off stays on screen for now. */
export function switchModule(moduleId: string, enabled: boolean): void {
  if (!enabled) {
    selection.pin(moduleId);
    warnIfLimiter(moduleId);
  }
  chain.setModuleEnabled(moduleId, enabled);
}

/** Puts a module into the chain with its current values, shows it and selects it for editing. */
export function addModule(moduleId: string): void {
  selection.pin(moduleId);
  chain.setModuleEnabled(moduleId, true);
  selection.select(moduleId);
  selection.liveMessage = t("voice.add.added", { module: moduleLabel(moduleId) });
  addFilterPanel.open = false;
}

/** Switches a module off and hides it; the selection moves to the module before it. */
export function removeModule(moduleId: string): void {
  if (!isRemovableModule(moduleId)) return;
  const visible = visibleOrder();
  const neighbour = visible[visible.indexOf(moduleId) - 1] ?? visible[visible.indexOf(moduleId) + 1];
  selection.unpin(moduleId);
  chain.setModuleEnabled(moduleId, false);
  if (selection.moduleId === moduleId) selection.select(neighbour ?? INPUT_MODULE);
  selection.liveMessage = t("voice.add.removed", { module: moduleLabel(moduleId) });
  warnIfLimiter(moduleId);
}

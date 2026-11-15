// Facts about the chain modules the Voice screen needs: which ones are fixed in place, which
// meter drives each tile's activity indicator, and how a UI hue maps to a control hue.
import { MODULE_VISUALS } from "$lib/audio";
import type { Hue as UiHue } from "$lib/ui";
import { HUES, type Hue as ControlHue } from "$lib/ui/audio";

export const INPUT_MODULE = "input_gain";
export const OUTPUT_MODULE = "output_gain";
/** Modules that stay at the ends of the chain; the others can be reordered. */
export const FIXED_MODULES: readonly string[] = [INPUT_MODULE, OUTPUT_MODULE];
/** Every module id the screen can select (the keys of the shared visuals table). */
export const MODULE_IDS: readonly string[] = Object.keys(MODULE_VISUALS);
export const DEFAULT_MODULE = INPUT_MODULE;

export function isFixedModule(moduleId: string): boolean {
  return FIXED_MODULES.includes(moduleId);
}

export function isModuleId(value: string): boolean {
  return MODULE_IDS.includes(value);
}

/** The hue a knob or meter can take: the design-system hue itself, or the accent for anything else. */
export function controlHue(hue: UiHue): ControlHue {
  return (HUES as readonly string[]).includes(hue) ? (hue as ControlHue) : "accent";
}

/**
 * Modules the user cannot remove from the chain: the limiter is the last safety net against
 * clipping (every factory preset keeps it on), so it always stays visible.
 */
export const MANDATORY_MODULES: readonly string[] = ["limiter"];

export function isMandatoryModule(moduleId: string): boolean {
  return MANDATORY_MODULES.includes(moduleId);
}

/** A fixed or mandatory module is always drawn; the others only while in use. */
export function isRemovableModule(moduleId: string): boolean {
  return !isFixedModule(moduleId) && !isMandatoryModule(moduleId);
}

export type ModuleGroupId = "cleanup" | "tone" | "dynamics" | "other";

/** The groups of the Add filter panel, in display order. */
export const MODULE_GROUP_ORDER: readonly ModuleGroupId[] = ["cleanup", "tone", "dynamics", "other"];

/** Which group each module belongs to; a module missing here lands in "other". */
const MODULE_GROUPS: Record<string, ModuleGroupId> = {
  denoise: "cleanup",
  gate: "cleanup",
  eq: "tone",
  deesser: "tone",
  saturation: "tone",
  compressor: "dynamics",
  limiter: "dynamics",
};

/** Position of each module inside its group (table order), so related modules read naturally. */
const MODULE_RANK = Object.keys(MODULE_GROUPS);

export function moduleGroup(moduleId: string): ModuleGroupId {
  return MODULE_GROUPS[moduleId] ?? "other";
}

export function moduleRank(moduleId: string): number {
  const rank = MODULE_RANK.indexOf(moduleId);
  return rank < 0 ? MODULE_RANK.length : rank;
}

/**
 * The full chain order after the visible modules were rearranged into `visibleOrder`: hidden
 * modules keep their own slots, so bringing one back puts it where it was.
 */
export function mergeVisibleOrder(fullOrder: readonly string[], visibleOrder: readonly string[]): string[] {
  const visible = new Set(visibleOrder);
  const queue = [...visibleOrder];
  return fullOrder.map((id) => (visible.has(id) ? (queue.shift() ?? id) : id));
}

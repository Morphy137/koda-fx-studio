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

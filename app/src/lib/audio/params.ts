// Parameter descriptors and values of the voice chain, plus the pure helpers that turn a
// descriptor into slider positions and display numbers. Tolerant of unknown kinds, units and
// extra fields coming from a newer backend.
import type { Open } from "./types";

export type ParamKind = Open<"float" | "bool" | "choice">;
export type ParamUnit = Open<"db" | "ms" | "hz" | "ratio" | "percent" | "none">;
export type ParamValue = number | boolean | string;

/** Static metadata of one parameter (`audio_describe_params`). */
export interface ParamDescriptor {
  /** Stable id such as `compressor.threshold_db` or `eq.band3.gain_db`. */
  id: string;
  module: string;
  /** Sub-group inside the module (`band3`), or null. */
  group: string | null;
  /** The id without module and group prefix. */
  name: string;
  kind: ParamKind;
  unit: ParamUnit;
  /** Range of a float; zero for the other kinds. */
  min: number;
  max: number;
  default: ParamValue;
  /** Allowed ids of a choice. */
  options: string[];
  /** Granularity of a float counted from `min` (1 = whole numbers), or null/absent when continuous. */
  step?: number | null;
}

/** Current values of every parameter, the preset/character they match, and the master FX switch. */
export interface ParamValues {
  values: Record<string, ParamValue>;
  preset: string | null;
  /** True while the voice chain or its module order differ from what the active preset has saved. */
  preset_modified: boolean;
  character: string | null;
  /** True while the fx values differ from what the active character has saved. */
  character_modified: boolean;
  fx_enabled: boolean;
  /** The seven reorderable modules, first to last. */
  chain_order: string[];
}

/** The parameters of one module, in the order of the backend. */
export interface ModuleView {
  id: string;
  /** The on/off switch, absent for the gain stages. */
  enabled: ParamDescriptor | null;
  params: ParamDescriptor[];
}

export const ENABLED_PARAM_NAME = "enabled";
export const FX_MODULE_PREFIX = "fx_";

/** True when `moduleId` belongs to the voice-FX block rather than the core voice chain. */
export function isFxModule(moduleId: string): boolean {
  return moduleId.startsWith(FX_MODULE_PREFIX);
}

/** Number of positions of the slider that edits a float parameter. */
export const SLIDER_STEPS = 1000;
/** Percent parameters are fractions that are shown multiplied by this. */
const PERCENT_FACTOR = 100;
/** Decimals kept in the value sent to the backend. */
const SENT_DECIMALS = 3;
/** Ranges up to this width show two decimals for unitless parameters. */
const NARROW_UNITLESS_RANGE = 30;
/** Ranges at least this wide show whole milliseconds. */
const WIDE_MILLISECOND_RANGE = 100;

export function isFloat(descriptor: ParamDescriptor): boolean {
  return descriptor.kind === "float";
}

export function isBool(descriptor: ParamDescriptor): boolean {
  return descriptor.kind === "bool";
}

export function isChoice(descriptor: ParamDescriptor): boolean {
  return descriptor.kind === "choice";
}

/** Splits descriptors into modules, keeping the backend order. */
export function groupByModule(descriptors: ParamDescriptor[]): ModuleView[] {
  const modules = new Map<string, ModuleView>();
  for (const descriptor of descriptors) {
    let view = modules.get(descriptor.module);
    if (!view) {
      view = { id: descriptor.module, enabled: null, params: [] };
      modules.set(descriptor.module, view);
    }
    if (descriptor.name === ENABLED_PARAM_NAME && !descriptor.group) {
      view.enabled = descriptor;
    } else {
      view.params.push(descriptor);
    }
  }
  return [...modules.values()];
}

/** Frequencies span decades, so their sliders use a logarithmic scale. */
function usesLogScale(descriptor: ParamDescriptor): boolean {
  return descriptor.unit === "hz" && descriptor.min > 0 && descriptor.max > descriptor.min;
}

/** Slider position (0 to `SLIDER_STEPS`) of a float value. */
export function valueToPosition(descriptor: ParamDescriptor, value: number): number {
  const { min, max } = descriptor;
  if (!(max > min)) return 0;
  const clamped = Math.min(max, Math.max(min, value));
  const fraction = usesLogScale(descriptor)
    ? Math.log(clamped / min) / Math.log(max / min)
    : (clamped - min) / (max - min);
  return Math.round(fraction * SLIDER_STEPS);
}

/** The float value a slider position stands for. */
export function positionToValue(descriptor: ParamDescriptor, position: number): number {
  const { min, max } = descriptor;
  const fraction = Math.min(1, Math.max(0, position / SLIDER_STEPS));
  const value = usesLogScale(descriptor)
    ? min * Math.pow(max / min, fraction)
    : min + fraction * (max - min);
  return Number(value.toFixed(SENT_DECIMALS));
}

/** True for a float that only takes whole numbers (a band count), which never shows decimals. */
export function isWholeStepped(descriptor: ParamDescriptor): boolean {
  return typeof descriptor.step === "number" && Number.isInteger(descriptor.step) && descriptor.step >= 1;
}

/** Decimals shown for a float parameter. */
export function decimalsFor(descriptor: ParamDescriptor): number {
  if (isWholeStepped(descriptor)) return 0;
  switch (descriptor.unit) {
    case "hz":
    case "percent":
      return 0;
    case "ms":
      return descriptor.max - descriptor.min >= WIDE_MILLISECOND_RANGE ? 0 : 1;
    case "db":
    case "ratio":
      return 1;
    default:
      return descriptor.max - descriptor.min <= NARROW_UNITLESS_RANGE ? 2 : 1;
  }
}

/** Converts a stored value to the number the user reads (percent is shown ×100). */
export function toDisplay(descriptor: ParamDescriptor, value: number): number {
  return descriptor.unit === "percent" ? value * PERCENT_FACTOR : value;
}

/** Converts a number typed by the user back to the stored value. */
export function fromDisplay(descriptor: ParamDescriptor, displayed: number): number {
  const typed = descriptor.unit === "percent" ? displayed / PERCENT_FACTOR : displayed;
  const value = isWholeStepped(descriptor) ? Math.round(typed) : typed;
  return Number(Math.min(descriptor.max, Math.max(descriptor.min, value)).toFixed(SENT_DECIMALS));
}

/** The displayed number as text, with the precision of its unit. */
export function formatNumber(descriptor: ParamDescriptor, value: number): string {
  return toDisplay(descriptor, value).toFixed(decimalsFor(descriptor));
}

/** Step of a numeric input that edits the displayed number. */
export function numberStep(descriptor: ParamDescriptor): number {
  return Math.pow(10, -decimalsFor(descriptor));
}

/** Range of a numeric input that edits the displayed number. */
export function displayRange(descriptor: ParamDescriptor): { min: number; max: number } {
  return { min: toDisplay(descriptor, descriptor.min), max: toDisplay(descriptor, descriptor.max) };
}

/** A numeric value, or the fallback when the backend sent something else. */
export function numericValue(value: ParamValue | undefined, fallback: number): number {
  return typeof value === "number" && Number.isFinite(value) ? value : fallback;
}

/** The band index (1-based) of an equaliser group such as `band3`, or null. */
export function bandNumber(group: string | null): number | null {
  const match = group === null ? null : /^band(\d+)$/.exec(group);
  return match ? Number(match[1]) : null;
}

/** Equaliser parameters keyed by band number, then by name (`gain_db`, `kind`, ...). */
export function groupBands(params: ParamDescriptor[]): Map<number, Map<string, ParamDescriptor>> {
  const bands = new Map<number, Map<string, ParamDescriptor>>();
  for (const descriptor of params) {
    const band = bandNumber(descriptor.group);
    if (band === null) continue;
    const entry = bands.get(band) ?? new Map<string, ParamDescriptor>();
    entry.set(descriptor.name, descriptor);
    bands.set(band, entry);
  }
  return bands;
}

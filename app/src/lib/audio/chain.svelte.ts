// Chain store: parameter descriptors and values of the voice chain, the module order, gate
// learning and the equaliser response. Controls are driven by `values`, never by the 30 Hz
// snapshot, so dragging a control is never overwritten by a snapshot.
//
// Reading: `chain.descriptor("compressor.threshold_db")` for metadata (kind, unit, min, max,
// default, options) and `chain.values["compressor.threshold_db"]` for the current value (per-key
// reactive). Group descriptors by module with `chain.modules`.
// Writing: `chain.setParam(descriptor, value)` (floats are throttled to the backend, other kinds are
// sent at once; the value shows immediately and the active preset is cleared).
// Meters of the modules live in `engine.meters`; the equaliser curve through `eqResponse` and
// `eqRevision` (it increases whenever the equaliser may have changed).
import { onParams, onShortcuts, audioApi } from "./api";
import type { UnlistenFn } from "./backend";
import { attempt, guarded, reportError, type Result } from "./errors";
import {
  groupByModule,
  isFloat,
  isFxModule,
  numericValue,
  type ModuleView,
  type ParamDescriptor,
  type ParamValue,
  type ParamValues,
} from "./params";
import { createThrottle, SLIDER_SEND_INTERVAL_MS } from "./throttle";
import {
  DEFAULT_SHORTCUT_BINDINGS,
  cloneShortcutBindings,
  type ShortcutBindings,
  type ShortcutsState,
} from "./types";

/** Parameters whose change redraws the equaliser curve. */
const EQ_PARAM_PREFIX = "eq.";
export const INPUT_GAIN_PARAM_ID = "input_gain.gain_db";
export const OUTPUT_GAIN_PARAM_ID = "output_gain.gain_db";
const ENABLED_SUFFIX = ".enabled";
/** Quiet time after the last effect edit before the backend is asked whether the voice still differs. */
const MODIFIED_CHECK_DELAY_MS = 200;

export class ChainStore {
  descriptors = $state.raw<ParamDescriptor[]>([]);
  values = $state<Record<string, ParamValue>>({});
  /** Active preset (`natural`, `user:<slug>`); kept while the voice chain is edited, null once it is deleted. */
  preset = $state<string | null>(null);
  /** True while the voice chain or its module order differ from what the active preset has saved. */
  presetModified = $state(false);
  /** Active voice character (`none`, `chipmunk`, `user:<slug>`, ...); kept while its fx values are edited. */
  activeCharacter = $state<string | null>(null);
  /** True while the fx values differ from what the active character has saved. */
  characterModified = $state(false);
  /** Increases whenever a voice is applied, reverted or switched, so views can re-derive what it uses. */
  voiceRevision = $state(0);
  /** Master voice FX bypass switch; false smoothly bypasses all `fx_*` slots. */
  fxEnabled = $state(true);
  /** The seven reorderable modules, first to last (`input_gain` and `output_gain` are fixed). */
  chainOrder = $state.raw<string[]>([]);
  /** Global shortcut bindings and any OS registration warnings from the desktop shell. */
  shortcuts = $state.raw<ShortcutsState>({
    bindings: cloneShortcutBindings(DEFAULT_SHORTCUT_BINDINGS),
    warnings: {},
  });
  /** Incremented whenever the equaliser settings may have changed on the backend. */
  eqRevision = $state(0);

  modules = $derived<ModuleView[]>(groupByModule(this.descriptors));
  fxModules = $derived<ModuleView[]>(this.modules.filter((module) => isFxModule(module.id)));
  loaded = $derived(this.descriptors.length > 0);
  inputGainDb = $derived(numericValue(this.values[INPUT_GAIN_PARAM_ID], 0));
  outputGainDb = $derived(numericValue(this.values[OUTPUT_GAIN_PARAM_ID], 0));

  #byId = $derived(new Map(this.descriptors.map((descriptor) => [descriptor.id, descriptor])));
  #throttles = new Map<string, (value: ParamValue) => void>();
  #unlisteners: UnlistenFn[] = [];
  #disposed = false;
  #modifiedTimer: ReturnType<typeof setTimeout> | undefined;

  /** Loads descriptors and values, and follows changes the backend makes by itself. */
  async init(): Promise<void> {
    this.#disposed = false;
    const listeners = await Promise.all([
      onParams((update) => this.acceptValues(update)),
      onShortcuts((state) => this.acceptShortcuts(state)),
    ]);
    if (this.#disposed) {
      listeners.forEach((unlisten) => unlisten());
      return;
    }
    this.#unlisteners = listeners;
    const [descriptors, shortcuts] = await Promise.all([
      guarded(() => audioApi.describeParams()),
      guarded(() => audioApi.getShortcuts()),
    ]);
    if (descriptors) this.descriptors = descriptors;
    if (shortcuts) this.acceptShortcuts(shortcuts);
    await this.refresh();
  }

  dispose(): void {
    this.#disposed = true;
    clearTimeout(this.#modifiedTimer);
    this.#unlisteners.forEach((unlisten) => unlisten());
    this.#unlisteners = [];
  }

  async refresh(): Promise<void> {
    const update = await guarded(() => audioApi.paramValues());
    if (update) this.acceptValues(update);
  }

  /** Replaces every value, e.g. after a preset, character or `audio://params` event. */
  acceptValues(update: ParamValues): void {
    this.values = { ...update.values };
    this.preset = update.preset;
    this.presetModified = update.preset_modified ?? false;
    if ((update.character ?? null) !== this.activeCharacter) this.voiceRevision += 1;
    this.activeCharacter = update.character ?? null;
    this.characterModified = update.character_modified ?? false;
    this.fxEnabled = update.fx_enabled ?? true;
    this.chainOrder = [...update.chain_order];
    this.eqRevision += 1;
  }

  acceptShortcuts(state: ShortcutsState): void {
    this.shortcuts = {
      bindings: cloneShortcutBindings(state.bindings),
      warnings: { ...state.warnings },
    };
  }

  descriptor(id: string): ParamDescriptor | undefined {
    return this.#byId.get(id);
  }

  /** The switch of a module: true/false, or null for the gain stages that have none. */
  moduleEnabled(moduleId: string): boolean | null {
    const id = `${moduleId}${ENABLED_SUFFIX}`;
    if (!this.#byId.has(id)) return null;
    return this.values[id] !== false;
  }

  setModuleEnabled(moduleId: string, enabled: boolean): void {
    const descriptor = this.descriptor(`${moduleId}${ENABLED_SUFFIX}`);
    if (descriptor) this.setParam(descriptor, enabled);
  }

  setParamById(id: string, value: ParamValue): void {
    const descriptor = this.descriptor(id);
    if (descriptor) this.setParam(descriptor, value);
  }

  setInputGainDb(gainDb: number): void {
    this.setParamById(INPUT_GAIN_PARAM_ID, gainDb);
  }

  /** Shows the value at once and sends it to the backend (floats are throttled). */
  setParam(descriptor: ParamDescriptor, value: ParamValue): void {
    this.values[descriptor.id] = value;
    if (isFxModule(descriptor.module)) this.characterModified = true;
    else if (this.preset !== null) this.presetModified = true;
    if (descriptor.id.startsWith(EQ_PARAM_PREFIX)) this.eqRevision += 1;
    if (isFloat(descriptor)) {
      this.#throttleFor(descriptor.id)(value);
      return;
    }
    void this.#send(descriptor.id, value);
  }

  /** Applies a preset by id (factory or `user:<slug>`); false when the backend refused. */
  async applyPreset(id: string): Promise<boolean> {
    const update = await guarded(() => audioApi.applyPreset(id));
    if (!update) return false;
    this.acceptValues(update);
    return true;
  }

  /**
   * Applies a voice character by id (`none`, `chipmunk`, `user:<slug>`, ...) with its saved values,
   * which also reverts unsaved edits; false when the backend refused.
   */
  async applyCharacter(id: string): Promise<boolean> {
    return this.#acceptVoice(await guarded(() => audioApi.applyCharacter(id)));
  }

  async nextCharacter(): Promise<boolean> {
    return this.#acceptVoice(await guarded(() => audioApi.nextCharacter()));
  }

  async prevCharacter(): Promise<boolean> {
    return this.#acceptVoice(await guarded(() => audioApi.prevCharacter()));
  }

  /** Brings back the deleted built-in presets and drops every override; false when refused. */
  async restoreFactoryPresets(): Promise<boolean> {
    const update = await guarded(() => audioApi.presetsRestoreFactory());
    if (!update) return false;
    this.acceptValues(update);
    return true;
  }

  /** Overwrites the active voice (a built-in becomes an override) with the current fx values. */
  async saveActiveCharacter(): Promise<boolean> {
    const update = await guarded(() => audioApi.characterSaveActive());
    if (!update) return false;
    this.acceptValues(update);
    return true;
  }

  /** Accepts the values of a freshly applied voice, which counts as a new voice even when the id repeats. */
  #acceptVoice(update: ParamValues | null | undefined): boolean {
    if (!update) return false;
    this.voiceRevision += 1;
    this.acceptValues(update);
    return true;
  }

  /** Enables or bypasses the entire FX block without changing character or FX parameter values. */
  async setFxEnabled(enabled: boolean): Promise<boolean> {
    const previous = this.fxEnabled;
    this.fxEnabled = enabled;
    const result = await attempt(() => audioApi.setFxEnabled(enabled));
    if (result.ok) {
      this.acceptValues(result.value);
      return true;
    }
    this.fxEnabled = previous;
    reportError(result.error);
    return false;
  }

  async radioPttStart(): Promise<void> {
    await guarded(() => audioApi.radioPttStart());
  }

  async radioPttEnd(): Promise<void> {
    await guarded(() => audioApi.radioPttEnd());
  }

  async bleepStart(): Promise<void> {
    await guarded(() => audioApi.bleepStart());
  }

  async bleepEnd(): Promise<void> {
    await guarded(() => audioApi.bleepEnd());
  }

  /** Validates, saves and registers global shortcuts; returns the error without losing bindings on failure. */
  async updateShortcuts(shortcuts: ShortcutBindings): Promise<Result<ShortcutsState>> {
    const result = await attempt(() => audioApi.setShortcuts(shortcuts));
    if (result.ok) this.acceptShortcuts(result.value);
    return result;
  }

  async resetShortcuts(): Promise<boolean> {
    const next = await guarded(() => audioApi.resetShortcuts());
    if (!next) return false;
    this.acceptShortcuts(next);
    return true;
  }

  /** Moves the reorderable modules into a new order; reverts if the backend refuses it. */
  async setChainOrder(order: string[]): Promise<boolean> {
    const previous = this.chainOrder;
    this.chainOrder = [...order];
    if (this.preset !== null) this.presetModified = true;
    const result = await attempt(() => audioApi.setChainOrder(order));
    if (result.ok) {
      this.acceptValues(result.value);
      return true;
    }
    this.chainOrder = previous;
    reportError(result.error);
    return false;
  }

  /** Starts or finishes the gate's "learn silence" run. */
  async gateLearn(learning: boolean): Promise<void> {
    await guarded(() => audioApi.gateLearn(learning));
  }

  /** The equaliser response in dB at each frequency (hertz); empty on failure. */
  async eqResponse(frequencies: number[]): Promise<number[]> {
    return (await guarded(() => audioApi.eqResponse(frequencies))) ?? [];
  }

  #throttleFor(id: string): (value: ParamValue) => void {
    let throttled = this.#throttles.get(id);
    if (!throttled) {
      throttled = createThrottle((value: ParamValue) => this.#send(id, value), SLIDER_SEND_INTERVAL_MS);
      this.#throttles.set(id, throttled);
    }
    return throttled;
  }

  /**
   * An edit marks the voice modified at once; this asks the backend afterwards, because editing a
   * value back to the saved one makes the voice match again. Only the flag is taken from the reply,
   * so a control being dragged is never overwritten.
   */
  #scheduleModifiedCheck(): void {
    clearTimeout(this.#modifiedTimer);
    this.#modifiedTimer = setTimeout(async () => {
      const update = await guarded(() => audioApi.paramValues());
      if (!update || this.#disposed) return;
      this.characterModified = update.character_modified ?? false;
      this.presetModified = update.preset_modified ?? false;
    }, MODIFIED_CHECK_DELAY_MS);
  }

  async #send(id: string, value: ParamValue): Promise<void> {
    const result = await attempt(() => audioApi.setParam(id, value));
    if (result.ok) {
      this.#scheduleModifiedCheck();
      return;
    }
    reportError(result.error);
    await this.refresh();
  }
}

export const chain = new ChainStore();

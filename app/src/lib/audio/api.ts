// Typed layer over every command and event of the backend. Argument names are camelCase here
// (Tauri converts `gainDb` to `gain_db`); payload fields stay snake_case, as the backend sends.
import { invoke, listen, type UnlistenFn } from "./backend";
import type { ParamDescriptor, ParamValue, ParamValues } from "./params";
import type {
  AppInfo,
  AppNotice,
  AudioDevice,
  AudioEvent,
  AudioSettings,
  AudioSnapshot,
  BehaviorPatch,
  BehaviorSettings,
  CharacterEntry,
  PresetEntry,
  ShortcutBindings,
  ShortcutsState,
  VisualFrame,
  VisualLayout,
} from "./types";

export const SNAPSHOT_EVENT = "audio://snapshot";
export const PARAMS_EVENT = "audio://params";
export const ENGINE_EVENT = "audio://event";
export const VISUAL_EVENT = "audio://visual";
export const NOTICE_EVENT = "app://notice";
export const SHORTCUTS_EVENT = "shortcuts://changed";

/** The frontend's opaque preferences object. */
export type UiPrefsObject = Record<string, unknown>;

export const audioApi = {
  appInfo: () => invoke<AppInfo>("app_info"),
  appQuit: () => invoke<void>("app_quit"),

  listDevices: () => invoke<AudioDevice[]>("audio_list_devices"),
  start: () => invoke<AudioSnapshot>("audio_start"),
  stop: () => invoke<AudioSnapshot>("audio_stop"),
  snapshot: () => invoke<AudioSnapshot>("audio_snapshot"),
  applySettings: (settings: AudioSettings) => invoke<AudioSettings>("audio_apply_settings", { settings }),
  setMonitorEnabled: (enabled: boolean) => invoke<AudioSettings>("audio_set_monitor_enabled", { enabled }),
  setMonitorGainDb: (gainDb: number) => invoke<AudioSettings>("audio_set_monitor_gain_db", { gainDb }),
  setInputGainDb: (gainDb: number) => invoke<AudioSettings>("audio_set_input_gain_db", { gainDb }),
  setMuted: (muted: boolean) => invoke<boolean>("audio_set_muted", { muted }),

  describeParams: () => invoke<ParamDescriptor[]>("audio_describe_params"),
  paramValues: () => invoke<ParamValues>("audio_param_values"),
  /** Resolves with the value the backend stored (clamped). */
  setParam: (id: string, value: ParamValue) => invoke<ParamValue>("audio_set_param", { id, value }),
  setParams: (changes: Record<string, ParamValue>) => invoke<ParamValues>("audio_set_params", { changes }),
  getChainOrder: () => invoke<string[]>("audio_get_chain_order"),
  setChainOrder: (order: string[]) => invoke<ParamValues>("audio_set_chain_order", { order }),
  gateLearn: (learning: boolean) => invoke<void>("audio_gate_learn", { learning }),
  eqResponse: (frequencies: number[]) => invoke<number[]>("audio_eq_response", { frequencies }),

  setVisualizer: (enabled: boolean) => invoke<void>("audio_set_visualizer", { enabled }),
  visualLayout: () => invoke<VisualLayout>("audio_visual_layout"),

  presetsList: () => invoke<PresetEntry[]>("audio_presets_list"),
  applyPreset: (id: string) => invoke<ParamValues>("audio_apply_preset", { id }),
  presetSave: (name: string) => invoke<PresetEntry>("audio_preset_save", { name }),
  presetOverwrite: (id: string) => invoke<PresetEntry>("audio_preset_overwrite", { id }),
  presetRename: (id: string, name: string) => invoke<PresetEntry>("audio_preset_rename", { id, name }),
  presetDelete: (id: string) => invoke<void>("audio_preset_delete", { id }),
  /** Opens a native save dialog; resolves with the path, or null when cancelled. */
  presetExport: (id: string) => invoke<string | null>("audio_preset_export", { id }),
  /** Opens a native open dialog; imports without applying. Null when cancelled. */
  presetImport: () => invoke<PresetEntry | null>("audio_preset_import"),

  listCharacters: () => invoke<CharacterEntry[]>("audio_list_characters"),
  characterSave: (name: string) => invoke<CharacterEntry>("audio_character_save", { name }),
  characterRename: (id: string, name: string) => invoke<CharacterEntry>("audio_character_rename", { id, name }),
  characterDelete: (id: string) => invoke<void>("audio_character_delete", { id }),
  applyCharacter: (id: string) => invoke<ParamValues>("audio_apply_character", { id }),
  nextCharacter: () => invoke<ParamValues>("audio_next_character"),
  prevCharacter: () => invoke<ParamValues>("audio_prev_character"),
  setFxEnabled: (enabled: boolean) => invoke<ParamValues>("audio_set_fx_enabled", { enabled }),
  radioPttStart: () => invoke<void>("audio_radio_ptt_start"),
  radioPttEnd: () => invoke<void>("audio_radio_ptt_end"),

  getShortcuts: () => invoke<ShortcutsState>("shortcuts_get"),
  setShortcuts: (shortcuts: ShortcutBindings) => invoke<ShortcutsState>("shortcuts_set", { shortcuts }),
  resetShortcuts: () => invoke<ShortcutsState>("shortcuts_reset"),

  behaviorGet: () => invoke<BehaviorSettings>("behavior_get"),
  behaviorUpdate: (patch: BehaviorPatch) => invoke<BehaviorSettings>("behavior_update", { patch }),
  uiPrefsGet: () => invoke<UiPrefsObject>("ui_prefs_get"),
  uiPrefsSet: (value: UiPrefsObject) => invoke<void>("ui_prefs_set", { value }),
  notices: () => invoke<AppNotice[]>("app_notices"),
};

export function onSnapshot(handler: (snapshot: AudioSnapshot) => void): Promise<UnlistenFn> {
  return listen<AudioSnapshot>(SNAPSHOT_EVENT, handler);
}

/** Parameter values changed by something other than the UI's own `setParam` calls. */
export function onParams(handler: (values: ParamValues) => void): Promise<UnlistenFn> {
  return listen<ParamValues>(PARAMS_EVENT, handler);
}

export function onEngineEvent(handler: (event: AudioEvent) => void): Promise<UnlistenFn> {
  return listen<AudioEvent>(ENGINE_EVENT, handler);
}

export function onVisual(handler: (frame: VisualFrame) => void): Promise<UnlistenFn> {
  return listen<VisualFrame>(VISUAL_EVENT, handler);
}

export function onNotice(handler: (notice: AppNotice) => void): Promise<UnlistenFn> {
  return listen<AppNotice>(NOTICE_EVENT, handler);
}

export function onShortcuts(handler: (state: ShortcutsState) => void): Promise<UnlistenFn> {
  return listen<ShortcutsState>(SHORTCUTS_EVENT, handler);
}

// Typed layer over every command and event of the backend. Argument names are camelCase here
// (Tauri converts `gainDb` to `gain_db`); payload fields stay snake_case, as the backend sends.
import { invoke, listen, type UnlistenFn } from "./backend";
import type {
  FirstRunPatch,
  FirstRunState,
  FirstRunStatus,
  InstallResult,
  PackCandidate,
} from "$lib/setup/types";
import type { ParamDescriptor, ParamValue, ParamValues } from "./params";
import type {
  AppInfo,
  AddOutcome,
  AppNotice,
  AudioDevice,
  AudioEvent,
  AudioSettings,
  AudioSnapshot,
  BehaviorPatch,
  BehaviorSettings,
  CharacterEntry,
  ImpulseResponseInfo,
  PlaybackState,
  PresetEntry,
  SoundColour,
  SoundInfo,
  SoundMode,
  SoundShortcutOutcome,
  SoundboardMix,
  ShortcutBindings,
  ShortcutsState,
  SnapshotUpdate,
  VisualFrame,
  VisualLayout,
} from "./types";

export const SNAPSHOT_EVENT = "audio://snapshot";
export const PARAMS_EVENT = "audio://params";
export const ENGINE_EVENT = "audio://event";
export const VISUAL_EVENT = "audio://visual";
export const NOTICE_EVENT = "app://notice";
export const SHORTCUTS_EVENT = "shortcuts://changed";
export const SOUNDBOARD_LIBRARY_EVENT = "soundboard://library";
export const SOUNDBOARD_SOUND_EVENT = "soundboard://sound";
export const SOUNDBOARD_PLAYBACK_EVENT = "soundboard://playback";

/** The frontend's opaque preferences object. */
export type UiPrefsObject = Record<string, unknown>;

export const audioApi = {
  appInfo: () => invoke<AppInfo>("app_info"),
  appQuit: () => invoke<void>("app_quit"),
  diagnosticsReport: () => invoke<string>("diagnostics_report"),
  diagnosticsOpenLogs: () => invoke<void>("diagnostics_open_logs"),
  licencesOpen: () => invoke<void>("licences_open"),

  listDevices: () => invoke<AudioDevice[]>("audio_list_devices"),
  start: () => invoke<AudioSnapshot>("audio_start"),
  stop: () => invoke<AudioSnapshot>("audio_stop"),
  snapshot: () => invoke<AudioSnapshot>("audio_snapshot"),
  applySettings: (settings: AudioSettings) => invoke<AudioSettings>("audio_apply_settings", { settings }),
  setMonitorEnabled: (enabled: boolean) => invoke<AudioSettings>("audio_set_monitor_enabled", { enabled }),
  setMonitorGainDb: (gainDb: number) => invoke<AudioSettings>("audio_set_monitor_gain_db", { gainDb }),
  setFeedbackAutoDuck: (enabled: boolean) => invoke<AudioSettings>("audio_set_feedback_auto_duck", { enabled }),
  acknowledgeFeedback: () => invoke<void>("audio_acknowledge_feedback"),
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
  presetsRestoreFactory: () => invoke<ParamValues>("audio_presets_restore_factory"),

  listCharacters: () => invoke<CharacterEntry[]>("audio_list_characters"),
  characterSave: (name: string) => invoke<CharacterEntry>("audio_character_save", { name }),
  characterSaveActive: () => invoke<ParamValues>("audio_character_save_active"),
  characterRename: (id: string, name: string) => invoke<CharacterEntry>("audio_character_rename", { id, name }),
  characterDelete: (id: string) => invoke<ParamValues>("audio_character_delete", { id }),
  charactersRestoreFactory: () => invoke<ParamValues>("audio_characters_restore_factory"),
  applyCharacter: (id: string) => invoke<ParamValues>("audio_apply_character", { id }),
  nextCharacter: () => invoke<ParamValues>("audio_next_character"),
  prevCharacter: () => invoke<ParamValues>("audio_prev_character"),
  setFxEnabled: (enabled: boolean) => invoke<ParamValues>("audio_set_fx_enabled", { enabled }),
  radioPttStart: () => invoke<void>("audio_radio_ptt_start"),
  radioPttEnd: () => invoke<void>("audio_radio_ptt_end"),
  bleepStart: () => invoke<void>("audio_bleep_start"),
  bleepEnd: () => invoke<void>("audio_bleep_end"),

  getShortcuts: () => invoke<ShortcutsState>("shortcuts_get"),
  setShortcuts: (shortcuts: ShortcutBindings) => invoke<ShortcutsState>("shortcuts_set", { shortcuts }),
  resetShortcuts: () => invoke<ShortcutsState>("shortcuts_reset"),

  behaviorGet: () => invoke<BehaviorSettings>("behavior_get"),
  behaviorUpdate: (patch: BehaviorPatch) => invoke<BehaviorSettings>("behavior_update", { patch }),
  uiPrefsGet: () => invoke<UiPrefsObject>("ui_prefs_get"),
  uiPrefsSet: (value: UiPrefsObject) => invoke<void>("ui_prefs_set", { value }),
  notices: () => invoke<AppNotice[]>("app_notices"),
};

export const firstRunApi = {
  /** The progress reconciled with the devices and the VB-Cable driver found now. */
  status: () => invoke<FirstRunStatus>("first_run_status"),
  update: (patch: FirstRunPatch) => invoke<FirstRunState>("first_run_update", { patch }),
  restartSetup: () => invoke<FirstRunState>("first_run_restart_setup"),
  openDownloadPage: () => invoke<void>("first_run_open_download_page"),
  /** The newest `VBCABLE_Driver_Pack*.zip` in the Downloads folder, if any. */
  findPack: () => invoke<PackCandidate | null>("first_run_find_pack"),
  /** Native picker for the zip or installer (`folder`: an extracted folder); null when cancelled. */
  pickPack: (folder: boolean) => invoke<string | null>("first_run_pick_pack", { folder }),
  /** Extracts, verifies and runs VB-Audio's installer elevated; resolves when it exits. */
  install: (path: string) => invoke<InstallResult>("first_run_install", { path }),
  restartWindows: () => invoke<void>("first_run_restart_windows"),
};

export const impulseResponseApi = {
  list: () => invoke<ImpulseResponseInfo[]>("ir_list"),
  /** Opens a native file dialog and adds the chosen file to the library; null when cancelled. */
  add: () => invoke<ImpulseResponseInfo | null>("ir_add"),
  /** Opens a native file dialog and replaces impulse response `id` in place; null when cancelled. */
  replace: (id: string) => invoke<ImpulseResponseInfo | null>("ir_replace", { id }),
  /** Removes impulse response `id` and deletes its kept copy. */
  remove: (id: string) => invoke<void>("ir_remove", { id }),
};

export const soundboardApi = {
  list: () => invoke<SoundInfo[]>("soundboard_list"),
  /** Opens a native file dialog; resolves with the chosen paths (empty when cancelled). */
  pickFiles: () => invoke<string[]>("soundboard_pick_files"),
  /** Returns at once; the new sounds are `loading` and arrive as sound events when decoded. */
  add: (paths: string[]) => invoke<AddOutcome>("soundboard_add", { paths }),
  remove: (id: string) => invoke<void>("soundboard_remove", { id }),
  rename: (id: string, name: string) => invoke<SoundInfo>("soundboard_rename", { id, name }),
  /** `ids` must list every sound exactly once. */
  reorder: (ids: string[]) => invoke<SoundInfo[]>("soundboard_reorder", { ids }),
  setVolume: (id: string, volume: number) => invoke<SoundInfo>("soundboard_set_volume", { id, volume }),
  setTrim: (id: string, startMs: number, endMs: number | null) =>
    invoke<SoundInfo>("soundboard_set_trim", { id, startMs, endMs }),
  setMode: (id: string, mode: SoundMode) => invoke<SoundInfo>("soundboard_set_mode", { id, mode }),
  setColour: (id: string, colour: SoundColour) => invoke<SoundInfo>("soundboard_set_colour", { id, colour }),
  setShortcut: (id: string, shortcut: string | null) =>
    invoke<SoundShortcutOutcome>("soundboard_set_shortcut", { id, shortcut }),
  reload: (id: string) => invoke<SoundInfo>("soundboard_reload", { id }),
  /** What a pad does: starts, retriggers or stops the sound according to its mode. */
  trigger: (id: string) => invoke<void>("soundboard_trigger", { id }),
  toggle: (id: string) => invoke<void>("soundboard_toggle", { id }),
  stop: (id: string) => invoke<void>("soundboard_stop", { id }),
  stopAll: () => invoke<void>("soundboard_stop_all"),
  playback: () => invoke<PlaybackState>("soundboard_playback"),
  mixGet: () => invoke<SoundboardMix>("soundboard_mix_get"),
  mixSet: (mix: SoundboardMix) => invoke<SoundboardMix>("soundboard_mix_set", { mix }),
};

export function onSnapshot(handler: (snapshot: SnapshotUpdate) => void): Promise<UnlistenFn> {
  return listen<SnapshotUpdate>(SNAPSHOT_EVENT, handler);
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

export function onSoundboardLibrary(handler: (sounds: SoundInfo[]) => void): Promise<UnlistenFn> {
  return listen<SoundInfo[]>(SOUNDBOARD_LIBRARY_EVENT, handler);
}

export function onSoundboardSound(handler: (sound: SoundInfo) => void): Promise<UnlistenFn> {
  return listen<SoundInfo>(SOUNDBOARD_SOUND_EVENT, handler);
}

export function onSoundboardPlayback(handler: (state: PlaybackState) => void): Promise<UnlistenFn> {
  return listen<PlaybackState>(SOUNDBOARD_PLAYBACK_EVENT, handler);
}

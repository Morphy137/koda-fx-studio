// Simulated backend for `npm run dev` in a plain browser (no Tauri): the same commands and events as
// the Rust service, with a believable engine behind them. It is only ever imported dynamically
// from `backend.ts` under `import.meta.env.DEV`, so it never reaches a production bundle.
//
// Persistence in `localStorage` (key `fs.mock.state`): device selection, parameter values, the
// active preset and chain order, user presets, behaviour switches and the UI preferences object.
// Handy from the browser console: `window.__fsMock` (see `installDevTools`).
import { isFxModule, type ParamDescriptor, type ParamValue, type ParamValues } from "../params";
import type {
  AppNotice,
  AudioEvent,
  AudioSettings,
  AudioSnapshot,
  BehaviorSettings,
  EngineState,
  EngineStatus,
  CharacterEntry,
  PresetEntry,
  ReconnectReason,
  ServiceError,
  SoundInfo,
  ShortcutBindings,
  ShortcutsState,
  StreamInfo,
  StreamMode,
  VisualFrame,
  VisualLayout,
} from "../types";
import { DEFAULT_BEHAVIOR, DEFAULT_SHORTCUT_BINDINGS, SHORTCUT_ACTIONS, cloneShortcutBindings } from "../types";
import {
  CHARACTER_IDS,
  DEFAULT_CHAIN_ORDER,
  DEFAULT_CHARACTER_ID,
  DEFAULT_FX_ENABLED,
  DEFAULT_PRESET_ID,
  FACTORY_CHARACTERS,
  FACTORY_PRESET_IDS,
  FACTORY_PRESETS,
  MOCK_DEVICES,
  PRESERVED_PARAM_IDS,
  buildDescriptors,
  defaultValues,
} from "./fixtures";
import { bandsFrom, responseDb } from "./eq";
import { SignalSimulator, type SimControls, type SimOutput } from "./signal";
import { mockMicInfo } from "./device-info";
import { ImpulseResponseMock } from "./impulse-response";
import { SoundboardMock } from "./soundboard";
import { createMicHardwareMock } from "./mic-hardware";
import { createAppProfilesMock } from "./app-profiles";
import { FirstRunMock } from "./first-run";

type Handler = (payload: never) => void;
type Args = Record<string, unknown>;

const STORAGE_KEY = "fs.mock.state";
const APP_VERSION = "0.1.0 (mock)";
const RUNNING_TICK_MS = 33;
const STOPPED_TICK_MS = 500;
const START_DELAY_MS = 250;
const RECONNECT_MS = 900;
const SAVE_DEBOUNCE_MS = 300;
const HARDWARE_MUTE_MIN_GAP_MS = 45_000;
const HARDWARE_MUTE_GAP_SPREAD_MS = 45_000;
const HARDWARE_MUTE_DURATION_MS = 6_000;
const MONITOR_GAIN_MIN_DB = -60;
const MONITOR_GAIN_MAX_DB = 12;
const LEARN_MARGIN_DB = 7;
const GATE_THRESHOLD_ID = "gate.threshold_db";
const MAX_PREFS_BYTES = 64 * 1024;
const SAMPLE_RATE = 48_000;
const DENOISER_LATENCY_FRAMES = 480;
/** DeepFilterNet 3 ("high quality" engine): 50 ms at 48 kHz. */
const HQ_DENOISER_LATENCY_FRAMES = 2400;
const PSOLA_LATENCY_FRAMES = 1920;
const BAND_COUNT = 48;
const BAND_MIN_HZ = 40;
const BAND_MAX_HZ = 20_000;
const SILENCE_FLOOR_DB = -90;
const BUCKETS_PER_SECOND = 100;
const FFT_SIZE = 2048;
const CABLE_NAME_MARKER = "CABLE";
const PERIOD_FRAMES = 480;
const FAILED_HRESULT = 0x88890004;
const USER_PRESET_PREFIX = "user:";

interface UserPreset {
  id: string;
  name: string;
  values: Record<string, ParamValue>;
  chain_order: string[];
}

interface UserCharacter {
  id: string;
  name: string;
  /** Only `fx_*` parameter values. */
  values: Record<string, ParamValue>;
}

/** A built-in voice the user saved over; the name stays null until it is renamed. */
interface FactoryOverride {
  name: string | null;
  values: Record<string, ParamValue>;
}

/** A built-in preset the user saved over; the name stays null until it is renamed. */
interface FactoryPresetOverride {
  name: string | null;
  values: Record<string, ParamValue>;
  chain_order: string[];
}

interface Persisted {
  settings: AudioSettings;
  values: Record<string, ParamValue>;
  preset: string | null;
  character: string | null;
  fxEnabled: boolean;
  chainOrder: string[];
  userPresets: UserPreset[];
  userCharacters: UserCharacter[];
  factoryOverrides: Record<string, FactoryOverride>;
  hiddenCharacters: string[];
  factoryPresetOverrides: Record<string, FactoryPresetOverride>;
  hiddenPresets: string[];
  behavior: BehaviorSettings;
  shortcuts: ShortcutBindings;
  uiPrefs: Record<string, unknown>;
}

const fail = (code: string, message = code): ServiceError => ({ code, message });
const MAX_SHORTCUT_CHARS = 64;
const MAX_DYNAMIC_CHOICE_ID_CHARS = 64;
const DYNAMIC_CHOICE_ID_RE = /^[a-z0-9_-]+$/;
const IR_PARAM_ID = "fx_ir_reverb.ir";
const NO_IR_ID = "none";

function isValidDynamicChoiceId(id: string): boolean {
  return id.length >= 1 && id.length <= MAX_DYNAMIC_CHOICE_ID_CHARS && DYNAMIC_CHOICE_ID_RE.test(id);
}
const MODIFIER_TOKENS = new Set([
  "ctrl",
  "control",
  "shift",
  "alt",
  "super",
  "cmd",
  "command",
  "meta",
  "commandorcontrol",
  "cmdorctrl",
]);

function hasControlChars(text: string): boolean {
  for (let i = 0; i < text.length; i += 1) {
    const code = text.charCodeAt(i);
    if (code < 0x20 || code === 0x7f) return true;
  }
  return false;
}

function canonicalBindingKey(binding: string): string {
  const parts = binding.split("+").map((part) => {
    const lower = part.trim().toLowerCase();
    if (lower === "control" || lower === "commandorcontrol" || lower === "cmdorctrl") return "ctrl";
    if (lower === "command") return "cmd";
    return lower;
  });
  const key = parts.pop();
  parts.sort();
  if (key !== undefined) parts.push(key);
  return parts.join("+");
}

function validateBinding(value: unknown, action: string): string | null {
  if (value === null) return null;
  if (typeof value !== "string") throw fail("audio.invalid_shortcut", action);
  const trimmed = value.trim();
  if (!trimmed || trimmed.length > MAX_SHORTCUT_CHARS || hasControlChars(trimmed)) {
    throw fail("audio.invalid_shortcut", action);
  }
  const parts = trimmed.split("+").map((part) => part.trim());
  if (parts.some((token) => !token || /\s/.test(token))) {
    throw fail("audio.invalid_shortcut", action);
  }
  if (MODIFIER_TOKENS.has(parts[parts.length - 1].toLowerCase())) {
    throw fail("audio.invalid_shortcut", action);
  }
  return parts.join("+");
}

const SHORTCUT_REFUSED_PREFIX = "super+";
const SHORTCUT_REFUSED_WARNING = "The operating system refused this shortcut: it is reserved.";

function isPlainObject(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function validateBindingMap(
  rawMap: unknown,
  mapName: string,
  seen: Set<string>,
): Record<string, string> {
  if (rawMap === undefined) return {};
  if (!isPlainObject(rawMap)) throw fail("audio.invalid_shortcut", mapName);
  const result: Record<string, string> = {};
  for (const [key, rawBinding] of Object.entries(rawMap)) {
    const targetId = key.trim();
    if (!targetId || typeof rawBinding !== "string") {
      throw fail("audio.invalid_shortcut", `${mapName}.${key}`);
    }
    const binding = validateBinding(rawBinding, `${mapName}.${targetId}`);
    if (binding === null) throw fail("audio.invalid_shortcut", `${mapName}.${targetId}`);
    const canonical = canonicalBindingKey(binding);
    if (seen.has(canonical)) {
      throw fail("audio.invalid_shortcut", `Duplicate shortcut: ${binding}`);
    }
    seen.add(canonical);
    result[targetId] = binding;
  }
  return result;
}

function validateShortcuts(raw: unknown): ShortcutBindings {
  if (!isPlainObject(raw)) {
    throw fail("audio.invalid_shortcut", "Expected shortcut bindings");
  }
  const seen = new Set<string>();
  const validated = cloneShortcutBindings(DEFAULT_SHORTCUT_BINDINGS);
  for (const action of SHORTCUT_ACTIONS) {
    const candidate = raw[action] === undefined ? DEFAULT_SHORTCUT_BINDINGS[action] : raw[action];
    const binding = validateBinding(candidate, action);
    if (binding !== null) {
      const canonical = canonicalBindingKey(binding);
      if (seen.has(canonical)) {
        throw fail("audio.invalid_shortcut", `Duplicate shortcut: ${binding}`);
      }
      seen.add(canonical);
    }
    validated[action] = binding;
  }
  validated.modules = validateBindingMap(raw.modules, "modules", seen);
  validated.presets = validateBindingMap(raw.presets, "presets", seen);
  validated.characters = validateBindingMap(raw.characters, "characters", seen);
  return validated;
}

function allShortcutBindings(bindings: ShortcutBindings): string[] {
  const result: string[] = [];
  for (const action of SHORTCUT_ACTIONS) {
    const binding = bindings[action];
    if (binding !== null) result.push(binding);
  }
  for (const map of [bindings.modules, bindings.presets, bindings.characters]) {
    for (const binding of Object.values(map)) {
      result.push(binding);
    }
  }
  return result;
}

function globalShortcutWarnings(bindings: ShortcutBindings): Record<string, string> {
  const warnings: Record<string, string> = {};
  for (const action of SHORTCUT_ACTIONS) {
    const binding = bindings[action];
    if (binding?.toLowerCase().startsWith(SHORTCUT_REFUSED_PREFIX)) {
      warnings[action] = SHORTCUT_REFUSED_WARNING;
    }
  }
  const groups: Array<[string, Record<string, string>]> = [
    ["module", bindings.modules],
    ["preset", bindings.presets],
    ["character", bindings.characters],
  ];
  for (const [prefix, map] of groups) {
    for (const [id, binding] of Object.entries(map)) {
      if (binding.toLowerCase().startsWith(SHORTCUT_REFUSED_PREFIX)) {
        warnings[`${prefix}:${id}`] = SHORTCUT_REFUSED_WARNING;
      }
    }
  }
  return warnings;
}

function normalizeCharacter(value: unknown, userIds: readonly string[]): string | null {
  if (value === undefined) return DEFAULT_CHARACTER_ID;
  if (typeof value !== "string") return DEFAULT_CHARACTER_ID;
  if (Object.hasOwn(FACTORY_CHARACTERS, value)) return value;
  // An active user character whose data is gone falls back to "none", like the real backend.
  return userIds.includes(value) ? value : DEFAULT_CHARACTER_ID;
}

function normalizeUserCharacters(value: unknown): UserCharacter[] {
  if (!Array.isArray(value)) return [];
  return value.filter(
    (entry): entry is UserCharacter =>
      typeof entry === "object" &&
      entry !== null &&
      typeof entry.id === "string" &&
      entry.id.startsWith(USER_PRESET_PREFIX) &&
      typeof entry.name === "string" &&
      typeof entry.values === "object" &&
      entry.values !== null,
  );
}

function normalizeFactoryOverrides(value: unknown): Record<string, FactoryOverride> {
  if (typeof value !== "object" || value === null) return {};
  const result: Record<string, FactoryOverride> = {};
  for (const [id, entry] of Object.entries(value)) {
    if (id === DEFAULT_CHARACTER_ID || !Object.hasOwn(FACTORY_CHARACTERS, id)) continue;
    if (typeof entry !== "object" || entry === null || typeof entry.values !== "object" || entry.values === null) continue;
    result[id] = { name: typeof entry.name === "string" ? entry.name : null, values: entry.values };
  }
  return result;
}

function normalizeHiddenCharacters(value: unknown): string[] {
  if (!Array.isArray(value)) return [];
  return value.filter(
    (id): id is string => typeof id === "string" && id !== DEFAULT_CHARACTER_ID && Object.hasOwn(FACTORY_CHARACTERS, id),
  );
}

function normalizeFactoryPresetOverrides(value: unknown): Record<string, FactoryPresetOverride> {
  if (typeof value !== "object" || value === null) return {};
  const result: Record<string, FactoryPresetOverride> = {};
  for (const [id, entry] of Object.entries(value)) {
    if (!Object.hasOwn(FACTORY_PRESETS, id)) continue;
    if (typeof entry !== "object" || entry === null || typeof entry.values !== "object" || entry.values === null) continue;
    const order = Array.isArray(entry.chain_order) ? entry.chain_order.filter((item: unknown) => typeof item === "string") : [];
    result[id] = {
      name: typeof entry.name === "string" ? entry.name : null,
      values: entry.values,
      chain_order: order.length === DEFAULT_CHAIN_ORDER.length ? order : [...DEFAULT_CHAIN_ORDER],
    };
  }
  return result;
}

function normalizeHiddenPresets(value: unknown): string[] {
  if (!Array.isArray(value)) return [];
  return value.filter((id): id is string => typeof id === "string" && Object.hasOwn(FACTORY_PRESETS, id));
}

function normalizeBindingMapLenient(rawMap: unknown, seen: Set<string>): Record<string, string> {
  if (!isPlainObject(rawMap)) return {};
  const result: Record<string, string> = {};
  for (const [key, rawBinding] of Object.entries(rawMap)) {
    const targetId = key.trim();
    if (!targetId || typeof rawBinding !== "string") continue;
    try {
      const binding = validateBinding(rawBinding, targetId);
      if (!binding) continue;
      const canonical = canonicalBindingKey(binding);
      if (seen.has(canonical)) continue;
      seen.add(canonical);
      result[targetId] = binding;
    } catch {
      // Ignore malformed persisted entries leniently.
    }
  }
  return result;
}

function normalizeShortcuts(value: unknown): ShortcutBindings {
  const defaults = cloneShortcutBindings(DEFAULT_SHORTCUT_BINDINGS);
  if (!isPlainObject(value)) return defaults;
  const seen = new Set<string>();
  const loaded = cloneShortcutBindings(DEFAULT_SHORTCUT_BINDINGS);
  for (const action of SHORTCUT_ACTIONS) {
    const rawField = value[action];
    let binding: string | null = defaults[action];
    if (rawField !== undefined) {
      try {
        binding = validateBinding(rawField, action);
      } catch {
        binding = defaults[action];
      }
    }
    if (binding !== null) {
      const canonical = canonicalBindingKey(binding);
      if (seen.has(canonical)) binding = null;
      else seen.add(canonical);
    }
    loaded[action] = binding;
  }
  loaded.modules = normalizeBindingMapLenient(value.modules, seen);
  loaded.presets = normalizeBindingMapLenient(value.presets, seen);
  loaded.characters = normalizeBindingMapLenient(value.characters, seen);
  return loaded;
}

function slugify(name: string): string {
  return name
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-+|-+$/g, "");
}

export class MockBackend {
  #descriptors: ParamDescriptor[] = buildDescriptors();
  #byId = new Map(this.#descriptors.map((entry) => [entry.id, entry]));
  #state: Persisted = this.#load();
  #listeners = new Map<string, Set<Handler>>();
  #sim = new SignalSimulator();
  #notices: AppNotice[] = [];
  #impulseResponses = new ImpulseResponseMock({
    onRemove: (id) => {
      if (this.#state.values[IR_PARAM_ID] === id) {
        this.#state.values[IR_PARAM_ID] = NO_IR_ID;
        this.#queueSave();
        this.#emitParams();
      }
    },
  });
  #soundboard = new SoundboardMock({
    emit: (event, payload) => this.#emit(event, payload),
    isEngineRunning: () => this.#engineState === "running",
    normaliseBinding: (binding) => validateBinding(binding, "sound") ?? binding,
    isActionBinding: (candidate) => {
      const key = canonicalBindingKey(candidate);
      return allShortcutBindings(this.#state.shortcuts).some((binding) => canonicalBindingKey(binding) === key);
    },
  });

  #micHardware = createMicHardwareMock((event, payload) => this.#emit(event, payload));
  #appProfiles = createAppProfilesMock((event, payload) => this.#emit(event, payload));
  #firstRun = new FirstRunMock();
  #running: boolean;
  #engineState: EngineState;
  #muted = false;
  #monitorEnabled = false;
  #feedbackDetected = false;
  #hardwareMuted = false;
  #cableMode: StreamMode = "exclusive";
  #visualizer = false;
  #reconnections = 0;
  #reason: ReconnectReason | null = null;
  #gateLearning = false;
  #learnedFloor: number | null = null;
  #learnSamples: number[] = [];
  #last: SimOutput | null = null;
  #lastTick = performance.now();
  #tickTimer: ReturnType<typeof setTimeout> | undefined;
  #saveTimer: ReturnType<typeof setTimeout> | undefined;
  #hardwareTimer: ReturnType<typeof setTimeout> | undefined;
  #autoHardwareMute = true;
  #noticeId = 0;

  constructor() {
    this.#running = this.#state.behavior.start_engine_on_launch;
    this.#engineState = this.#running ? "running" : "stopped";
    this.#restoreActivePresetValues();
    this.#restoreActiveCharacterValues();
    this.#tick();
    this.#scheduleHardwareMute();
    this.#installDevTools();
  }

  /* ----------------------------------- transport ----------------------------------- */

  async invoke<T>(command: string, args: Args = {}): Promise<T> {
    const handler = this.#commands()[command];
    if (!handler) throw fail("audio.unknown_command", `Unknown command ${command}`);
    return structuredClone(await handler(args)) as T;
  }

  async listen<T>(event: string, handler: (payload: T) => void): Promise<() => void> {
    const set = this.#listeners.get(event) ?? new Set<Handler>();
    set.add(handler as Handler);
    this.#listeners.set(event, set);
    return () => set.delete(handler as Handler);
  }

  #emit(event: string, payload: unknown): void {
    this.#listeners.get(event)?.forEach((handler) => handler(payload as never));
  }

  /* ------------------------------------ commands ------------------------------------ */

  #commands(): Record<string, (args: Args) => unknown> {
    return {
      app_info: () => ({ version: APP_VERSION }),
      app_quit: () => console.info("[mock] app_quit"),
      diagnostics_report: () => `Koda FX diagnostic report
Version:   ${APP_VERSION}
System:    mock backend
`,
      diagnostics_open_logs: () => console.info("[mock] diagnostics_open_logs"),
      licences_open: () => console.info("[mock] licences_open"),

      ...this.#micHardware,
      ...this.#appProfiles,
      ...this.#firstRun.commands(),

      audio_list_devices: () => this.#firstRun.devices(MOCK_DEVICES),
      device_mic_info: (args) => {
        const device = MOCK_DEVICES.find((entry) => entry.id === args.endpointId);
        if (!device) throw fail("audio.device_not_found");
        return mockMicInfo(device.id, device.name);
      },
      audio_start: () => this.#start(),
      audio_stop: () => this.#stop(),
      audio_snapshot: () => this.#snapshot(),
      audio_apply_settings: (args) => this.#applySettings(args.settings as AudioSettings),
      audio_set_monitor_enabled: (args) => {
        this.#monitorEnabled = Boolean(args.enabled);
        if (!this.#monitorEnabled) this.#feedbackDetected = false;
        return this.#settings();
      },
      audio_set_feedback_auto_duck: (args) => this.#patchSettings({ feedback_auto_duck: Boolean(args.enabled) }),
      audio_acknowledge_feedback: () => {
        this.#feedbackDetected = false;
      },
      audio_set_monitor_gain_db: (args) =>
        this.#patchSettings({
          monitor_gain_db: Math.min(MONITOR_GAIN_MAX_DB, Math.max(MONITOR_GAIN_MIN_DB, Number(args.gainDb))),
        }),
      audio_set_input_gain_db: (args) => {
        this.#setValue("input_gain.gain_db", Number(args.gainDb));
        return this.#settings();
      },
      audio_set_muted: (args) => {
        this.#muted = Boolean(args.muted);
        return this.#muted;
      },

      audio_describe_params: () => this.#descriptors,
      audio_param_values: () => this.#paramValues(),
      audio_set_param: (args) => {
        const id = String(args.id);
        const stored = this.#setValue(id, args.value as ParamValue);
        this.#queueSave();
        return stored;
      },
      audio_set_params: (args) => {
        const changes = args.changes as Record<string, ParamValue>;
        Object.entries(changes).forEach(([id, value]) => this.#setValue(id, value));
        this.#queueSave();
        return this.#paramValues();
      },
      audio_get_chain_order: () => this.#state.chainOrder,
      audio_set_chain_order: (args) => this.#setChainOrder(args.order as string[]),
      audio_gate_learn: (args) => this.#gateLearn(Boolean(args.learning)),
      audio_eq_response: (args) => responseDb(bandsFrom(this.#controls()), args.frequencies as number[]),

      audio_set_visualizer: (args) => {
        const enabled = Boolean(args.enabled);
        if (enabled && !this.#visualizer) this.#sim.resetVisual();
        this.#visualizer = enabled;
      },
      audio_visual_layout: () => this.#visualLayout(),

      audio_presets_list: () => this.#presetEntries(),
      audio_list_presets: () => [...FACTORY_PRESET_IDS],
      audio_apply_preset: (args) => this.#applyPreset(String(args.id)),
      audio_preset_save: (args) => this.#savePreset(String(args.name)),
      audio_preset_overwrite: (args) => this.#overwritePreset(String(args.id)),
      audio_preset_rename: (args) => this.#renamePreset(String(args.id), String(args.name)),
      audio_preset_delete: (args) => this.#deletePreset(String(args.id)),
      audio_preset_export: (args) => this.#exportPreset(String(args.id)),
      audio_preset_import: () => this.#importPreset(),
      audio_presets_restore_factory: () => this.#restoreFactoryPresets(),

      audio_list_characters: () => this.#characterEntries(),
      audio_character_save: (args) => this.#saveCharacter(String(args.name)),
      audio_character_save_active: () => this.#saveActiveCharacter(),
      audio_character_rename: (args) => this.#renameCharacter(String(args.id), String(args.name)),
      audio_character_delete: (args) => this.#deleteCharacter(String(args.id)),
      audio_characters_restore_factory: () => this.#restoreFactoryCharacters(),
      audio_apply_character: (args) => this.#applyCharacter(String(args.id)),
      audio_next_character: () => this.#cycleCharacter(1),
      audio_prev_character: () => this.#cycleCharacter(-1),
      audio_set_fx_enabled: (args) => this.#setFxEnabled(Boolean(args.enabled)),
      audio_radio_ptt_start: () => undefined,
      audio_radio_ptt_end: () => undefined,
      audio_bleep_start: () => undefined,
      audio_bleep_end: () => undefined,

      shortcuts_get: () => this.#shortcutsState(),
      shortcuts_set: (args) => this.#setShortcuts(args.shortcuts),
      shortcuts_reset: () => this.#resetShortcuts(),

      ...this.#impulseResponses.commands(),
      ...this.#soundboard.commands(),

      behavior_get: () => this.#state.behavior,
      behavior_update: (args) => {
        this.#state.behavior = { ...this.#state.behavior, ...(args.patch as Partial<BehaviorSettings>) };
        this.#queueSave();
        return this.#state.behavior;
      },
      ui_prefs_get: () => this.#state.uiPrefs,
      ui_prefs_set: (args) => this.#setUiPrefs(args.value),
      app_notices: () => this.#notices,
    };
  }

  /* ----------------------------------- engine state ----------------------------------- */

  #start(): AudioSnapshot {
    if (!this.#running) {
      this.#running = true;
      this.#engineState = "starting";
      setTimeout(() => {
        if (this.#running && this.#engineState === "starting") this.#engineState = "running";
      }, START_DELAY_MS);
    }
    return this.#snapshot();
  }

  #stop(): AudioSnapshot {
    this.#running = false;
    this.#engineState = "stopped";
    this.#last = null;
    this.#gateLearning = false;
    return this.#snapshot();
  }

  /** A device change restarts a running engine: it reports reconnecting, then running again. */
  #restart(reason: ReconnectReason): void {
    if (!this.#running) return;
    this.#engineState = "reconnecting";
    this.#reason = reason;
    this.#emit("audio://event", { type: "reconnecting", reason } satisfies AudioEvent);
    setTimeout(() => {
      if (!this.#running) return;
      this.#engineState = "running";
      this.#reason = null;
      this.#reconnections += 1;
      this.#emit("audio://event", { type: "reconnected" } satisfies AudioEvent);
    }, RECONNECT_MS);
  }

  #settings(): AudioSettings {
    return {
      ...this.#state.settings,
      monitor_enabled: this.#monitorEnabled,
      input_gain_db: Number(this.#state.values["input_gain.gain_db"]),
      preset: this.#state.preset,
      character: this.#state.character,
      fx_enabled: this.#state.fxEnabled,
    };
  }

  #patchSettings(patch: Partial<AudioSettings>): AudioSettings {
    this.#state.settings = { ...this.#state.settings, ...patch, monitor_enabled: false };
    this.#queueSave();
    return this.#settings();
  }

  #applySettings(requested: AudioSettings): AudioSettings {
    const find = (id: string | null) => (id === null ? undefined : MOCK_DEVICES.find((device) => device.id === id));
    for (const id of [requested.capture_device_id, requested.cable_device_id, requested.monitor_device_id]) {
      if (id !== null && !find(id)) throw fail("audio.device_not_found");
    }
    if (find(requested.monitor_device_id)?.name.includes(CABLE_NAME_MARKER)) throw fail("audio.monitor_is_cable");
    const changed =
      requested.capture_device_id !== this.#state.settings.capture_device_id ||
      requested.cable_device_id !== this.#state.settings.cable_device_id ||
      requested.monitor_device_id !== this.#state.settings.monitor_device_id;
    this.#monitorEnabled = Boolean(requested.monitor_enabled);
    this.#patchSettings({
      capture_device_id: requested.capture_device_id,
      cable_device_id: requested.cable_device_id,
      monitor_device_id: requested.monitor_device_id,
      monitor_gain_db: requested.monitor_gain_db,
    });
    if (changed) this.#restart({ kind: "devices_changed" });
    return this.#settings();
  }

  #deviceName(id: string | null, flow: "capture" | "render", prefer?: (name: string) => boolean): string {
    const chosen = MOCK_DEVICES.find((device) => device.id === id);
    if (chosen) return chosen.name;
    const candidates = MOCK_DEVICES.filter((device) => device.flow === flow);
    return (candidates.find((device) => prefer?.(device.name)) ?? candidates.find((device) => device.is_default) ?? candidates[0]).name;
  }

  #stream(
    role: "capture" | "cable" | "monitor",
    deviceId: string | null,
    name: string,
    mode: StreamMode,
    format: StreamInfo["sample_format"],
    channels: number,
  ): StreamInfo {
    return {
      role,
      device_id: deviceId ?? MOCK_DEVICES.find((device) => device.name === name)?.id ?? `auto:${role}`,
      device_name: name,
      mode,
      sample_rate: SAMPLE_RATE,
      channels,
      sample_format: format,
      period_frames: PERIOD_FRAMES,
      buffer_frames: role === "cable" ? 960 : 1440,
    };
  }

  #engineStatus(): EngineStatus {
    const settings = this.#state.settings;
    const last = this.#last;
    const alive = this.#engineState === "running";
    const path = (underruns: number) => ({
      primed: alive,
      ring_fill_frames: alive ? 960 + Math.random() * 24 : 0,
      resample_ratio: 1.00002,
      underruns,
      underrun_frames: underruns * 480,
      overrun_frames: 0,
    });
    return {
      state: this.#engineState,
      failure:
        this.#engineState === "failed"
          ? { stream: "capture", hresult: FAILED_HRESULT, description: "The audio processor was lost." }
          : null,
      capture: this.#stream(
        "capture",
        settings.capture_device_id,
        this.#deviceName(settings.capture_device_id, "capture"),
        "shared",
        "float32",
        1,
      ),
      cable: this.#stream(
        "cable",
        settings.cable_device_id,
        this.#deviceName(settings.cable_device_id, "render", (name) => name.includes(CABLE_NAME_MARKER)),
        this.#cableMode,
        "pcm24_packed",
        2,
      ),
      monitor: this.#monitorEnabled
        ? this.#stream(
            "monitor",
            settings.monitor_device_id,
            this.#deviceName(settings.monitor_device_id, "render", (name) => !name.includes(CABLE_NAME_MARKER)),
            "shared",
            "float32",
            2,
          )
        : null,
      monitor_available: true,
      monitor_enabled: this.#monitorEnabled,
      monitor_stream_open: this.#monitorEnabled,
      monitor_gain_db: settings.monitor_gain_db,
      input: { peak: last?.inputPeak ?? 0, rms: last?.inputRms ?? 0 },
      output: { peak: last?.outputPeak ?? 0, rms: last?.outputRms ?? 0 },
      hardware_muted: this.#hardwareMuted && this.#activeMicHasHardwareMute(settings.capture_device_id),
      cable_path: path(this.#reconnections > 0 ? 1 : 0),
      monitor_path: path(0),
      captured_frames: Math.round(performance.now() * (SAMPLE_RATE / 1000)),
      capture_discontinuities: 0,
      processor_latency_frames: this.#processorLatencyFrames(),
      latency: {
        cable_ms: alive ? 21.5 : null,
        monitor_ms: alive && this.#monitorEnabled ? 18.2 : null,
      },
      reconnect_reason: this.#reason,
      reconnections: this.#reconnections,
      monitor_availability: alive ? "available" : "unavailable",
      feedback: {
        detected: this.#feedbackDetected,
        ducked: this.#feedbackDetected && settings.feedback_auto_duck,
        auto_duck: settings.feedback_auto_duck,
      },
    };
  }

  #snapshot(): AudioSnapshot {
    const running = this.#running;
    return {
      running,
      engine: running ? this.#engineStatus() : null,
      settings: this.#settings(),
      meters: running && this.#last ? { ...this.#last.meters, gate: { ...this.#last.meters.gate, learned_floor_db: this.#learnedFloor } } : null,
      muted: this.#muted,
      chain_order: this.#state.chainOrder,
      visualizer: this.#visualizer,
      recovery: null,
    };
  }

  #visualLayout(): VisualLayout {
    const ratio = BAND_MAX_HZ / BAND_MIN_HZ;
    return {
      sample_rate: SAMPLE_RATE,
      fft_size: FFT_SIZE,
      band_count: BAND_COUNT,
      band_edges_hz: Array.from({ length: BAND_COUNT + 1 }, (_, index) => BAND_MIN_HZ * Math.pow(ratio, index / BAND_COUNT)),
      floor_db: SILENCE_FLOOR_DB,
      waveform_buckets_per_second: BUCKETS_PER_SECOND,
    };
  }

  /* ----------------------------------- simulation loop ----------------------------------- */

  #controls(): SimControls {
    return {
      value: (id) => Number(this.#state.values[id]),
      flag: (id) => this.#state.values[id] === true,
      choice: (id) => String(this.#state.values[id]),
      muted: this.#muted,
      hardwareMuted: this.#hardwareMuted && this.#activeMicHasHardwareMute(this.#state.settings.capture_device_id),
      gateLearning: this.#gateLearning,
    };
  }

  /** Denoiser plus the two PSOLA-based FX (auto-tune and pitch), each 40 ms at 48 kHz. */
  #processorLatencyFrames(): number {
    const fxActive = this.#state.fxEnabled;
    const psola = ["fx_autotune.enabled", "fx_pitch.enabled"].filter((id) => fxActive && this.#flag(id)).length;
    const denoise = this.#state.values["denoise.engine"] === "high_quality" ? HQ_DENOISER_LATENCY_FRAMES : DENOISER_LATENCY_FRAMES;
    return (this.#flag("denoise.enabled") ? denoise : 0) + psola * PSOLA_LATENCY_FRAMES;
  }

  #flag(id: string): boolean {
    return this.#state.values[id] === true;
  }

  #tick = (): void => {
    const now = performance.now();
    const dtMs = Math.min(now - this.#lastTick, 250);
    this.#lastTick = now;
    const alive = this.#running && this.#engineState === "running";
    let frame: VisualFrame | null = null;
    if (alive) {
      const wantVisual = this.#visualizer;
      const output = this.#sim.step(dtMs, this.#controls(), wantVisual);
      this.#last = output;
      frame = output.visual;
      if (this.#gateLearning) this.#learnSamples.push(output.roomNoiseDb);
    }
    this.#emit("audio://snapshot", this.#snapshot());
    if (frame) this.#emit("audio://visual", frame);
    this.#tickTimer = setTimeout(this.#tick, this.#running ? RUNNING_TICK_MS : STOPPED_TICK_MS);
  };

  /** Only a known model (the K688 profile) reports its own mute; any other microphone never does. */
  #activeMicHasHardwareMute(captureDeviceId: string | null): boolean {
    const captures = MOCK_DEVICES.filter((device) => device.flow === "capture");
    const active = captureDeviceId
      ? captures.find((device) => device.id === captureDeviceId)
      : captures.find((device) => device.is_default);
    return active?.profile === "fifine_k688";
  }

  #scheduleHardwareMute(): void {
    clearTimeout(this.#hardwareTimer);
    if (!this.#autoHardwareMute) return;
    const wait = HARDWARE_MUTE_MIN_GAP_MS + Math.random() * HARDWARE_MUTE_GAP_SPREAD_MS;
    this.#hardwareTimer = setTimeout(() => {
      this.setHardwareMuted(true);
      setTimeout(() => this.setHardwareMuted(false), HARDWARE_MUTE_DURATION_MS);
      this.#scheduleHardwareMute();
    }, wait);
  }

  setHardwareMuted(muted: boolean): void {
    if (this.#hardwareMuted === muted) return;
    this.#hardwareMuted = muted;
    this.#emit("audio://event", { type: "hardware_mute_changed", muted } satisfies AudioEvent);
  }

  /* ------------------------------------ parameters ------------------------------------ */

  #setValue(id: string, value: ParamValue): ParamValue {
    const descriptor = this.#byId.get(id);
    if (!descriptor) throw fail("audio.unknown_param", id);
    let stored: ParamValue;
    if (descriptor.kind === "float") {
      if (typeof value !== "number" || !Number.isFinite(value)) throw fail("audio.invalid_param_value", id);
      const clamped = Math.min(descriptor.max, Math.max(descriptor.min, value));
      const step = descriptor.step ?? 0;
      stored = step > 0 ? Math.min(descriptor.max, descriptor.min + Math.round((clamped - descriptor.min) / step) * step) : clamped;
    } else if (descriptor.kind === "bool") {
      if (typeof value !== "boolean") throw fail("audio.invalid_param_value", id);
      stored = value;
    } else {
      if (typeof value !== "string") throw fail("audio.invalid_param_value", id);
      if (descriptor.options.length === 0) {
        if (!isValidDynamicChoiceId(value)) throw fail("audio.invalid_param_value", id);
      } else if (!descriptor.options.includes(value)) {
        throw fail("audio.invalid_param_value", id);
      }
      stored = value;
    }
    this.#state.values[id] = stored;
    this.#queueSave();
    return stored;
  }

  #paramValues(): ParamValues {
    return {
      values: { ...this.#state.values },
      preset: this.#state.preset,
      preset_modified: this.#presetModified(),
      character: this.#state.character,
      character_modified: this.#characterModified(),
      fx_enabled: this.#state.fxEnabled,
      chain_order: [...this.#state.chainOrder],
    };
  }

  #emitParams(): void {
    this.#emit("audio://params", this.#paramValues());
  }

  #setChainOrder(order: string[]): ParamValues {
    const valid = order.length === DEFAULT_CHAIN_ORDER.length && DEFAULT_CHAIN_ORDER.every((id) => order.includes(id));
    if (!valid) throw fail("audio.invalid_chain_order", order.join(","));
    this.#state.chainOrder = [...order];
    this.#queueSave();
    return this.#paramValues();
  }

  #gateLearn(learning: boolean): void {
    if (learning) {
      if (!this.#running) throw fail("audio.not_running");
      if (!this.#flag("gate.enabled")) throw fail("audio.gate_disabled");
      this.#learnSamples = [];
      this.#gateLearning = true;
      return;
    }
    if (!this.#gateLearning) return;
    this.#gateLearning = false;
    const samples = this.#learnSamples;
    if (samples.length === 0) return;
    this.#learnedFloor = samples.reduce((sum, level) => sum + level, 0) / samples.length;
    this.#setValue(GATE_THRESHOLD_ID, this.#learnedFloor + LEARN_MARGIN_DB);
    this.#emitParams();
  }

  /* ------------------------------------- presets ------------------------------------- */

  #presetValues(id: string): { values: Record<string, ParamValue>; chainOrder: string[] } {
    if (id.startsWith(USER_PRESET_PREFIX)) {
      const user = this.#state.userPresets.find((preset) => preset.id === id);
      if (!user) throw fail("audio.unknown_preset", id);
      const voiceValues = Object.fromEntries(
        Object.entries(user.values).filter(([key]) => !isFxModule(key)),
      );
      return { values: { ...this.#state.values, ...voiceValues }, chainOrder: [...user.chain_order] };
    }
    const factory = FACTORY_PRESETS[id];
    if (!factory || this.#state.hiddenPresets.includes(id)) throw fail("audio.unknown_preset", id);
    const override = this.#state.factoryPresetOverrides[id];
    if (override) {
      return {
        values: { ...this.#state.values, ...override.values },
        chainOrder: [...override.chain_order],
      };
    }
    return {
      values: { ...defaultValues(this.#descriptors), ...factory, ...this.#preserved(), ...this.#preservedFx() },
      chainOrder: [...DEFAULT_CHAIN_ORDER],
    };
  }

  /** True while the voice chain or its order differ from what the active preset has saved. */
  #presetModified(): boolean {
    const id = this.#state.preset;
    if (id === null) return false;
    let saved: { values: Record<string, ParamValue>; chainOrder: string[] };
    try {
      saved = this.#presetValues(id);
    } catch {
      return false;
    }
    if (saved.chainOrder.join() !== this.#state.chainOrder.join()) return true;
    return Object.entries(saved.values).some(
      ([paramId, value]) =>
        !PRESERVED_PARAM_IDS.includes(paramId) && !isFxModule(paramId) && this.#state.values[paramId] !== value,
    );
  }

  /** Unsaved edits never survive a restart: the active preset loads with its saved values. */
  #restoreActivePresetValues(): void {
    const id = this.#state.preset;
    if (id === null) return;
    try {
      const { values, chainOrder } = this.#presetValues(id);
      this.#state.values = values;
      this.#state.chainOrder = chainOrder;
    } catch {
      this.#state.preset = null;
    }
  }

  #preserved(): Record<string, ParamValue> {
    return Object.fromEntries(PRESERVED_PARAM_IDS.map((id) => [id, this.#state.values[id]]));
  }

  #preservedFx(): Record<string, ParamValue> {
    return Object.fromEntries(
      Object.entries(this.#state.values).filter(([id]) => isFxModule(id)),
    );
  }

  #applyPreset(id: string): ParamValues {
    const { values, chainOrder } = this.#presetValues(id);
    this.#state.values = values;
    this.#state.chainOrder = chainOrder;
    this.#state.preset = id;
    this.#queueSave();
    return this.#paramValues();
  }

  #presetEntries(): PresetEntry[] {
    const factory = FACTORY_PRESET_IDS.filter((id) => !this.#state.hiddenPresets.includes(id)).map((id): PresetEntry => {
      const override = this.#state.factoryPresetOverrides[id];
      return { id, kind: "factory", name: override?.name ?? null, overridden: override !== undefined };
    });
    const user = this.#state.userPresets.map(
      (preset): PresetEntry => ({ id: preset.id, kind: "user", name: preset.name, overridden: false }),
    );
    return [...factory, ...user];
  }

  #currentPresetValues(): Record<string, ParamValue> {
    const values = { ...this.#state.values };
    PRESERVED_PARAM_IDS.forEach((id) => delete values[id]);
    Object.keys(values).forEach((id) => {
      if (isFxModule(id)) delete values[id];
    });
    return values;
  }

  #validName(name: string, ignoreId?: string): { name: string; id: string } {
    const trimmed = name.trim();
    const slug = slugify(trimmed);
    if (!slug) throw fail("audio.invalid_preset_name");
    const id = `${USER_PRESET_PREFIX}${slug}`;
    if (id !== ignoreId && this.#state.userPresets.some((preset) => preset.id === id)) {
      throw fail("audio.preset_name_conflict", trimmed);
    }
    return { name: trimmed, id };
  }

  #savePreset(name: string): PresetEntry {
    const valid = this.#validName(name);
    this.#state.userPresets.push({
      id: valid.id,
      name: valid.name,
      values: this.#currentPresetValues(),
      chain_order: [...this.#state.chainOrder],
    });
    this.#state.preset = valid.id;
    this.#queueSave();
    this.#emitParams();
    return { id: valid.id, kind: "user", name: valid.name, overridden: false };
  }

  #isFactoryPreset(id: string): boolean {
    if (!Object.hasOwn(FACTORY_PRESETS, id)) return false;
    if (this.#state.hiddenPresets.includes(id)) throw fail("audio.unknown_preset", id);
    return true;
  }

  #userPreset(id: string): UserPreset {
    if (!id.startsWith(USER_PRESET_PREFIX)) throw fail("audio.unknown_preset", id);
    const preset = this.#state.userPresets.find((entry) => entry.id === id);
    if (!preset) throw fail("audio.unknown_preset", id);
    return preset;
  }

  #overwritePreset(id: string): PresetEntry {
    if (this.#isFactoryPreset(id)) {
      const name = this.#state.factoryPresetOverrides[id]?.name ?? null;
      this.#state.factoryPresetOverrides[id] = {
        name,
        values: this.#currentPresetValues(),
        chain_order: [...this.#state.chainOrder],
      };
      this.#state.preset = id;
      this.#queueSave();
      this.#emitParams();
      return { id, kind: "factory", name, overridden: true };
    }
    const preset = this.#userPreset(id);
    preset.values = this.#currentPresetValues();
    preset.chain_order = [...this.#state.chainOrder];
    this.#state.preset = id;
    this.#queueSave();
    this.#emitParams();
    return { id, kind: "user", name: preset.name, overridden: false };
  }

  #renamePreset(id: string, name: string): PresetEntry {
    if (this.#isFactoryPreset(id)) {
      const valid = this.#validName(name);
      const saved = this.#presetValues(id);
      const values = Object.fromEntries(
        Object.entries(saved.values).filter(([key]) => !PRESERVED_PARAM_IDS.includes(key) && !isFxModule(key)),
      );
      this.#state.factoryPresetOverrides[id] = { name: valid.name, values, chain_order: saved.chainOrder };
      this.#queueSave();
      this.#emitParams();
      return { id, kind: "factory", name: valid.name, overridden: true };
    }
    const preset = this.#userPreset(id);
    const valid = this.#validName(name, id);
    if (this.#state.preset === id) this.#state.preset = valid.id;
    preset.id = valid.id;
    preset.name = valid.name;
    this.#queueSave();
    this.#emitParams();
    return { id: valid.id, kind: "user", name: valid.name, overridden: false };
  }

  #deletePreset(id: string): void {
    if (this.#isFactoryPreset(id)) {
      delete this.#state.factoryPresetOverrides[id];
      this.#state.hiddenPresets.push(id);
    } else {
      this.#userPreset(id);
      this.#state.userPresets = this.#state.userPresets.filter((preset) => preset.id !== id);
    }
    if (this.#state.preset === id) this.#state.preset = null;
    this.#queueSave();
    this.#emitParams();
  }

  #restoreFactoryPresets(): ParamValues {
    this.#state.factoryPresetOverrides = {};
    this.#state.hiddenPresets = [];
    const active = this.#state.preset;
    if (active !== null && Object.hasOwn(FACTORY_PRESETS, active)) this.#applyPreset(active);
    this.#queueSave();
    this.#emitParams();
    return this.#paramValues();
  }

  #exportPreset(id: string): string {
    const name = id.startsWith(USER_PRESET_PREFIX) ? this.#userPreset(id).name : id;
    return `C:\\Users\\Mock\\Documents\\${slugify(name)}.fifine-preset.json`;
  }

  #importPreset(): PresetEntry {
    let index = 1;
    let name = "Imported preset";
    while (this.#state.userPresets.some((preset) => preset.id === `${USER_PRESET_PREFIX}${slugify(name)}`)) {
      index += 1;
      name = `Imported preset ${index}`;
    }
    const id = `${USER_PRESET_PREFIX}${slugify(name)}`;
    this.#state.userPresets.push({
      id,
      name,
      values: { ...FACTORY_PRESETS.podcast },
      chain_order: [...DEFAULT_CHAIN_ORDER],
    });
    this.#queueSave();
    this.#emitParams();
    return { id, kind: "user", name, overridden: false };
  }

  /* -------------------------------- characters, shortcuts -------------------------------- */

  #isHidden(id: string): boolean {
    return id !== DEFAULT_CHARACTER_ID && this.#state.hiddenCharacters.includes(id);
  }

  /** The fx values a character has saved: the user file, the override or the factory set. */
  #characterValues(id: string): Record<string, ParamValue> {
    if (Object.hasOwn(FACTORY_CHARACTERS, id)) {
      if (this.#isHidden(id)) throw fail("audio.unknown_character", id);
      return this.#state.factoryOverrides[id]?.values ?? FACTORY_CHARACTERS[id];
    }
    const user = this.#state.userCharacters.find((entry) => entry.id === id);
    if (!user) throw fail("audio.unknown_character", id);
    return user.values;
  }

  /** Every fx parameter at the value the character has saved (unmentioned ones at their default). */
  #savedFx(id: string): Record<string, ParamValue> {
    const saved = this.#characterValues(id);
    const result: Record<string, ParamValue> = {};
    for (const descriptor of this.#descriptors) {
      if (isFxModule(descriptor.module)) result[descriptor.id] = saved[descriptor.id] ?? descriptor.default;
    }
    return result;
  }

  #currentFx(): Record<string, ParamValue> {
    return Object.fromEntries(Object.entries(this.#state.values).filter(([id]) => isFxModule(id)));
  }

  #characterModified(): boolean {
    const id = this.#state.character ?? DEFAULT_CHARACTER_ID;
    let saved: Record<string, ParamValue>;
    try {
      saved = this.#savedFx(id);
    } catch {
      return false;
    }
    return Object.entries(saved).some(([paramId, value]) => this.#state.values[paramId] !== value);
  }

  /** Unsaved edits never survive a restart: the active voice loads with its saved values. */
  #restoreActiveCharacterValues(): void {
    try {
      this.#applyCharacter(this.#state.character ?? DEFAULT_CHARACTER_ID);
    } catch {
      this.#applyCharacter(DEFAULT_CHARACTER_ID);
    }
  }

  #applyCharacter(id: string): ParamValues {
    const saved = this.#savedFx(id);
    Object.entries(saved).forEach(([paramId, value]) => {
      this.#setValue(paramId, value);
    });
    this.#state.character = id;
    this.#queueSave();
    return this.#paramValues();
  }

  #characterEntries(): CharacterEntry[] {
    const factory = CHARACTER_IDS.filter((id) => !this.#isHidden(id)).map((id): CharacterEntry => {
      const override = this.#state.factoryOverrides[id];
      return { id, kind: "factory", name: override?.name ?? null, overridden: override !== undefined };
    });
    const user = [...this.#state.userCharacters]
      .sort((a, b) => a.name.toLowerCase().localeCompare(b.name.toLowerCase()))
      .map((entry): CharacterEntry => ({ id: entry.id, kind: "user", name: entry.name, overridden: false }));
    return [...factory, ...user];
  }

  #cycleCharacter(delta: 1 | -1): ParamValues {
    const ids = this.#characterEntries().map((entry) => entry.id);
    const current = this.#state.character;
    const index = current === null ? -1 : ids.indexOf(current);
    const targetIndex =
      index === -1 ? (delta > 0 ? 0 : ids.length - 1) : (index + delta + ids.length) % ids.length;
    return this.#applyCharacter(ids[targetIndex]);
  }

  #validCharacterName(name: string, ignoreId?: string): { name: string; id: string } {
    const trimmed = name.trim();
    const slug = slugify(trimmed);
    if (!slug) throw fail("audio.invalid_preset_name");
    const taken = this.#state.userCharacters.some(
      (entry) => entry.id !== ignoreId && entry.name.toLowerCase() === trimmed.toLowerCase(),
    );
    if (taken) throw fail("audio.preset_name_conflict", trimmed);
    let id = `${USER_PRESET_PREFIX}${slug}`;
    let suffix = 2;
    while (id !== ignoreId && this.#state.userCharacters.some((entry) => entry.id === id)) {
      id = `${USER_PRESET_PREFIX}${slug}-${suffix}`;
      suffix += 1;
    }
    return { name: trimmed, id };
  }

  /** Accepts any known character but the clean voice. */
  #editableCharacter(id: string): void {
    if (id === DEFAULT_CHARACTER_ID) throw fail("audio.character_read_only", id);
    if (Object.hasOwn(FACTORY_CHARACTERS, id)) return;
    if (!this.#state.userCharacters.some((candidate) => candidate.id === id)) {
      throw fail("audio.unknown_character", id);
    }
  }

  #userCharacter(id: string): UserCharacter {
    const entry = this.#state.userCharacters.find((candidate) => candidate.id === id);
    if (!entry) throw fail("audio.unknown_character", id);
    return entry;
  }

  #saveCharacter(name: string): CharacterEntry {
    const valid = this.#validCharacterName(name);
    this.#state.userCharacters.push({ id: valid.id, name: valid.name, values: this.#currentFx() });
    this.#state.character = valid.id;
    this.#queueSave();
    this.#emitParams();
    return { id: valid.id, kind: "user", name: valid.name, overridden: false };
  }

  #saveActiveCharacter(): ParamValues {
    const id = this.#state.character ?? DEFAULT_CHARACTER_ID;
    this.#editableCharacter(id);
    if (Object.hasOwn(FACTORY_CHARACTERS, id)) {
      this.#state.factoryOverrides[id] = {
        name: this.#state.factoryOverrides[id]?.name ?? null,
        values: this.#currentFx(),
      };
    } else {
      this.#userCharacter(id).values = this.#currentFx();
    }
    this.#queueSave();
    this.#emitParams();
    return this.#paramValues();
  }

  #renameCharacter(id: string, name: string): CharacterEntry {
    this.#editableCharacter(id);
    if (Object.hasOwn(FACTORY_CHARACTERS, id)) {
      const valid = this.#validCharacterName(name);
      this.#state.factoryOverrides[id] = { name: valid.name, values: this.#savedFx(id) };
      this.#queueSave();
      this.#emitParams();
      return { id, kind: "factory", name: valid.name, overridden: true };
    }
    const entry = this.#userCharacter(id);
    const valid = this.#validCharacterName(name, id);
    entry.name = valid.name;
    this.#queueSave();
    this.#emitParams();
    return { id, kind: "user", name: valid.name, overridden: false };
  }

  #deleteCharacter(id: string): ParamValues {
    this.#editableCharacter(id);
    if (Object.hasOwn(FACTORY_CHARACTERS, id)) {
      delete this.#state.factoryOverrides[id];
      if (!this.#state.hiddenCharacters.includes(id)) this.#state.hiddenCharacters.push(id);
    } else {
      this.#state.userCharacters = this.#state.userCharacters.filter((entry) => entry.id !== id);
    }
    if (this.#state.character === id) this.#applyCharacter(DEFAULT_CHARACTER_ID);
    this.#queueSave();
    this.#emitParams();
    return this.#paramValues();
  }

  #restoreFactoryCharacters(): ParamValues {
    this.#state.factoryOverrides = {};
    this.#state.hiddenCharacters = [];
    const active = this.#state.character;
    if (active !== null && Object.hasOwn(FACTORY_CHARACTERS, active)) this.#applyCharacter(active);
    this.#queueSave();
    this.#emitParams();
    return this.#paramValues();
  }

  #setFxEnabled(enabled: boolean): ParamValues {
    this.#state.fxEnabled = enabled;
    this.#queueSave();
    return this.#paramValues();
  }

  #shortcutsState(): ShortcutsState {
    return {
      bindings: cloneShortcutBindings(this.#state.shortcuts),
      warnings: {
        ...globalShortcutWarnings(this.#state.shortcuts),
        ...this.#soundboard.shortcutWarnings(),
      },
    };
  }

  #setShortcuts(raw: unknown): ShortcutsState {
    const validated = validateShortcuts(raw);
    const sounds = this.#soundboard.commands().soundboard_list({}) as SoundInfo[];
    for (const binding of allShortcutBindings(validated)) {
      const key = canonicalBindingKey(binding);
      if (sounds.some((sound) => sound.shortcut !== null && canonicalBindingKey(sound.shortcut) === key)) {
        throw fail("audio.shortcut_conflict", binding);
      }
    }
    this.#state.shortcuts = validated;
    this.#queueSave();
    const state = this.#shortcutsState();
    this.#emit("shortcuts://changed", state);
    return state;
  }

  #resetShortcuts(): ShortcutsState {
    return this.#setShortcuts(cloneShortcutBindings(DEFAULT_SHORTCUT_BINDINGS));
  }

  /* --------------------------------- preferences, notices --------------------------------- */

  #setUiPrefs(value: unknown): void {
    if (typeof value !== "object" || value === null || Array.isArray(value)) throw fail("audio.invalid_ui_prefs");
    if (JSON.stringify(value).length > MAX_PREFS_BYTES) throw fail("audio.invalid_ui_prefs");
    this.#state.uiPrefs = value as Record<string, unknown>;
    this.#queueSave();
  }

  raiseNotice(code: AppNotice["code"], error: ServiceError | null = null): void {
    this.#noticeId += 1;
    const notice: AppNotice = { id: this.#noticeId, code, backup_path: null, reason: null, error };
    this.#notices.push(notice);
    this.#emit("app://notice", notice);
  }

  /* ------------------------------------- persistence ------------------------------------- */

  #freshState(): Persisted {
    const descriptors = buildDescriptors();
    const natural = { ...defaultValues(descriptors), ...FACTORY_PRESETS[DEFAULT_PRESET_ID] };
    return {
      settings: {
        capture_device_id: null,
        cable_device_id: null,
        monitor_device_id: null,
        monitor_enabled: false,
        monitor_gain_db: 0,
        feedback_auto_duck: true,
        input_gain_db: 0,
        preset: DEFAULT_PRESET_ID,
        character: DEFAULT_CHARACTER_ID,
        fx_enabled: DEFAULT_FX_ENABLED,
      },
      values: natural,
      preset: DEFAULT_PRESET_ID,
      character: DEFAULT_CHARACTER_ID,
      fxEnabled: DEFAULT_FX_ENABLED,
      chainOrder: [...DEFAULT_CHAIN_ORDER],
      userPresets: [],
      userCharacters: [],
      factoryOverrides: {},
      hiddenCharacters: [],
      factoryPresetOverrides: {},
      hiddenPresets: [],
      behavior: { ...DEFAULT_BEHAVIOR },
      shortcuts: cloneShortcutBindings(DEFAULT_SHORTCUT_BINDINGS),
      uiPrefs: {},
    };
  }

  #load(): Persisted {
    const fresh = this.#freshState();
    try {
      const raw = localStorage.getItem(STORAGE_KEY);
      if (!raw) return fresh;
      const stored = JSON.parse(raw) as Partial<Persisted>;
      const userCharacters = normalizeUserCharacters(stored.userCharacters);
      return {
        ...fresh,
        ...stored,
        userCharacters,
        factoryOverrides: normalizeFactoryOverrides(stored.factoryOverrides),
        hiddenCharacters: normalizeHiddenCharacters(stored.hiddenCharacters),
        factoryPresetOverrides: normalizeFactoryPresetOverrides(stored.factoryPresetOverrides),
        hiddenPresets: normalizeHiddenPresets(stored.hiddenPresets),
        settings: {
          ...fresh.settings,
          ...stored.settings,
          // Monitoring always starts off (like software mute), ignoring any legacy stored value.
          monitor_enabled: false,
        },
        values: { ...fresh.values, ...stored.values },
        character: normalizeCharacter(
          stored.character,
          userCharacters.map((entry) => entry.id),
        ),
        fxEnabled: typeof stored.fxEnabled === "boolean" ? stored.fxEnabled : DEFAULT_FX_ENABLED,
        behavior: { ...fresh.behavior, ...stored.behavior },
        shortcuts: normalizeShortcuts(stored.shortcuts),
      };
    } catch {
      return fresh;
    }
  }

  #queueSave(): void {
    clearTimeout(this.#saveTimer);
    this.#saveTimer = setTimeout(() => {
      try {
        const { monitor_enabled: _monitor, ...persistedSettings } = this.#state.settings;
        localStorage.setItem(STORAGE_KEY, JSON.stringify({ ...this.#state, settings: persistedSettings }));
      } catch {
        // Storage is optional for the mock.
      }
    }, SAVE_DEBOUNCE_MS);
  }

  /* ------------------------------------ dev helpers ------------------------------------ */

  #installDevTools(): void {
    const tools = {
      /** Press or release the microphone's hardware mute. */
      hardwareMute: (muted: boolean) => this.setHardwareMuted(muted),
      /** Stop (or resume) the random hardware-mute episodes. */
      autoHardwareMute: (enabled: boolean) => {
        this.#autoHardwareMute = enabled;
        this.#scheduleHardwareMute();
      },
      /** Make the virtual cable run in shared mode, as when exclusive mode is unavailable. */
      cableMode: (mode: StreamMode) => {
        this.#cableMode = mode;
        if (mode !== "exclusive") {
          this.#emit("audio://event", { type: "cable_fell_back_to_shared", hresult: 0x8889000a, reason: "Exclusive mode unavailable" } satisfies AudioEvent);
        } else {
          this.#emit("audio://event", { type: "cable_restored_to_exclusive" } satisfies AudioEvent);
        }
      },
      /** Simulate the engine detecting acoustic feedback (needs monitoring on). */
      feedback: (detected = true) => {
        this.#feedbackDetected = detected && this.#monitorEnabled;
      },
      /** Raise a backend notice (a toast). */
      notice: (code: AppNotice["code"]) => this.raiseNotice(code),
      /** Put the engine in the failed state. */
      failEngine: () => {
        this.#engineState = "failed";
      },
      /** Forget everything stored by the mock and reload. */
      reset: () => {
        localStorage.removeItem(STORAGE_KEY);
        location.reload();
      },
    };
    const all = { ...tools, ...this.#firstRun.devTools() };
    (window as unknown as { __fsMock: typeof all }).__fsMock = all;
  }
}

export const mockBackend = new MockBackend();

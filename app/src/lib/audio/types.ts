// Types mirroring the serialised Rust structs of `fs-core-service`, `fs-audio-engine` and the
// Tauri layer. Enums are tolerant: unknown variants from a newer backend are plain strings, and
// objects may carry fields this UI version does not know about.

/** A string union that still accepts values this UI version does not know about. */
export type Open<Known extends string> = Known | (string & {});

export type DeviceFlow = Open<"capture" | "render">;
export type DeviceKind = Open<"microphone" | "virtual_cable" | "other">;
/** A known microphone model the app has extra handling for; null for any other microphone. */
export type MicProfile = Open<"fifine_k688">;
export type StreamMode = Open<"exclusive" | "shared" | "shared_fallback">;
export type StreamRole = Open<"capture" | "cable" | "monitor">;
export type EngineState = Open<"starting" | "running" | "failed" | "stopped" | "reconnecting">;
export type MonitorAvailability = Open<"available" | "recovering" | "unavailable">;

export type OutputRisk = Open<"speakers">;

export interface AudioDevice {
  id: string;
  name: string;
  flow: DeviceFlow;
  is_default: boolean;
  kind: DeviceKind;
  profile: MicProfile | null;
  /** Render endpoints: why monitoring through it may cause acoustic feedback; null when safe. */
  output_risk: OutputRisk | null;
  /** Identity of the USB device behind the endpoint; equal for a microphone and its own outputs. */
  usb_key: string | null;
}

/** `null` device ids mean automatic choice. The chain values are not part of it. */
export interface AudioSettings {
  capture_device_id: string | null;
  cable_device_id: string | null;
  monitor_device_id: string | null;
  monitor_enabled: boolean;
  monitor_gain_db: number;
  /** A detected feedback build-up cuts the monitored voice by itself until acknowledged. */
  feedback_auto_duck: boolean;
  input_gain_db: number;
  /** Id of the active preset (`natural`, `user:<slug>`, ...); edits keep it and mark it modified. */
  preset: string | null;
  /** Id of the active voice character (`none`, `chipmunk`, `user:<slug>`, ...); edits keep it and mark it modified. */
  character: string | null;
  /** Master voice FX switch; false bypasses all `fx_*` modules without changing parameters. */
  fx_enabled: boolean;
}

export interface StreamInfo {
  role: StreamRole;
  device_id: string;
  device_name: string;
  mode: StreamMode;
  sample_rate: number;
  channels: number;
  sample_format: Open<"float32" | "pcm24_packed" | "pcm16">;
  period_frames: number;
  buffer_frames: number;
}

/** Linear levels, 1.0 = full scale. */
export interface LevelReading {
  peak: number;
  rms: number;
}

export interface PathStatus {
  primed: boolean;
  ring_fill_frames: number;
  resample_ratio: number;
  underruns: number;
  underrun_frames: number;
  overrun_frames: number;
}

export interface LatencyEstimate {
  cable_ms: number | null;
  monitor_ms: number | null;
}

export interface StreamFailure {
  stream: StreamRole;
  hresult: number;
  description: string;
}

/** Why the engine is looking for a new session: tagged by `kind`, other fields vary. */
export interface ReconnectReason {
  kind: Open<"device_missing" | "device_lost" | "stream_failed" | "open_failed" | "devices_changed">;
  [field: string]: unknown;
}

export interface EngineStatus {
  state: EngineState;
  failure: StreamFailure | null;
  capture: StreamInfo | null;
  cable: StreamInfo | null;
  monitor: StreamInfo | null;
  monitor_available: boolean;
  monitor_enabled: boolean;
  monitor_stream_open: boolean;
  monitor_gain_db: number;
  input: LevelReading;
  output: LevelReading;
  hardware_muted: boolean;
  cable_path: PathStatus;
  monitor_path: PathStatus;
  captured_frames: number;
  capture_discontinuities: number;
  processor_latency_frames: number;
  latency: LatencyEstimate;
  reconnect_reason: ReconnectReason | null;
  reconnections: number;
  monitor_availability: MonitorAvailability;
  feedback: FeedbackStatus;
}

/** Live acoustic-feedback warning raised by the engine. */
export interface FeedbackStatus {
  detected: boolean;
  ducked: boolean;
  auto_duck: boolean;
}

/** Gain reduction of a dynamics processor, positive dB (0 = idle). */
export interface GainReductionMeter {
  gain_reduction_db: number;
}

export interface GateMeter extends GainReductionMeter {
  open: boolean;
  level_db: number;
  learned_floor_db: number | null;
  learning: boolean;
}

export interface DenoiseMeter {
  voice_probability: number;
  active: boolean;
  /** State of the high-quality engine's model; a requested switch completes once it is ready. */
  hq_status: "idle" | "loading" | "ready" | "failed";
}

export interface EchoCancelMeter {
  /** `cancelling`: the PC plays something and it is removed; `idle`: the PC is silent;
   * `no_reference`: what the PC plays cannot be captured; `unsupported`: wrong stream format. */
  state: "cancelling" | "idle" | "no_reference" | "unsupported";
  /** Echo removed (ERLE) in dB, once AEC3 has an estimate. */
  erle_db: number | null;
  /** Estimated echo path delay in ms, once AEC3 has an estimate. */
  delay_ms: number | null;
}

/** Voice chain meters; sent only while the engine runs. */
export interface ChainMeters {
  echo_cancel: EchoCancelMeter;
  gate: GateMeter;
  compressor: GainReductionMeter;
  deesser: GainReductionMeter;
  limiter: GainReductionMeter;
  denoise: DenoiseMeter;
  /** Momentary (400 ms) loudness of the chain output in LUFS; -70 means silence. */
  momentary_lufs: number;
  /** Short-term (3 s) loudness of the chain output in LUFS; -70 means silence. */
  short_term_lufs: number;
  latency_frames: number;
  latency_ms: number;
}

export interface AudioSnapshot {
  /** Session-only stream mode when reported by the backend. */
  stream_mode_active?: boolean;
  running: boolean;
  engine: EngineStatus | null;
  settings: AudioSettings;
  meters: ChainMeters | null;
  /** The software mute (never persisted). */
  muted: boolean;
  /** The seven reorderable modules, first to last. */
  chain_order: string[];
  /** Whether the backend currently produces visualiser frames. */
  visualizer: boolean;
  /** Set while a crashed engine waits to be rebuilt automatically (`running` is then false). */
  recovery?: RecoveryStatus | null;
}

/** An `audio://snapshot` payload: `settings` and `chain_order` are omitted while unchanged. */
export type SnapshotUpdate = Omit<AudioSnapshot, "settings" | "chain_order"> &
  Partial<Pick<AudioSnapshot, "settings" | "chain_order">>;

/** A pending automatic rebuild of an engine that died. */
export interface RecoveryStatus {
  /** The attempt that comes next (1 for the first). */
  attempt: number;
  /** Why the engine had to be rebuilt (technical, English). */
  reason: string;
  /** Milliseconds until the next attempt. */
  retry_in_ms: number;
}

/** An engine event: tagged by `type`, with variant-specific extra fields. */
export interface AudioEvent {
  type: Open<
    | "cable_fell_back_to_shared"
    | "stream_error"
    | "device_lost"
    | "hardware_mute_changed"
    | "reconnecting"
    | "reconnected"
    | "monitor_unavailable"
    | "monitor_restored"
    | "devices_changed"
    | "cable_restored_to_exclusive"
  >;
  [field: string]: unknown;
}

/** Error returned by every command. */
export interface ServiceError {
  code: string;
  message: string;
}

/* ---------------------------------- Visualiser ---------------------------------- */

export interface VisualLayout {
  sample_rate: number;
  fft_size: number;
  band_count: number;
  /** `band_count + 1` edges in hertz. */
  band_edges_hz: number[];
  floor_db: number;
  waveform_buckets_per_second: number;
}

/** Waveform buckets completed since the previous frame (min/max in -1..1, oldest first). */
export interface WaveformFrame {
  first_bucket: number;
  min: number[];
  max: number[];
}

export interface TapFrame {
  /** One level per band in dBFS, already smoothed. */
  spectrum: number[];
  waveform: WaveformFrame;
}

export interface VisualFrame {
  sample_rate: number;
  input: TapFrame;
  output: TapFrame;
  dropped_samples: { input: number; output: number };
}

/* ------------------------------ Presets and behaviour ------------------------------ */

export type PresetKind = Open<"factory" | "user">;

export interface PresetEntry {
  /** A factory id (`natural`) or `user:<slug>`. */
  id: string;
  kind: PresetKind;
  /** Display name of a user preset or of a renamed built-in; null for built-ins still named by their id. */
  name: string | null;
  /** True for a built-in the user saved over. */
  overridden: boolean;
}

/** A voice character in the list: a factory one (localised from its id) or one the user saved. */
export interface CharacterEntry {
  /** A factory id (`robot`) or `user:<slug>`. */
  id: string;
  kind: PresetKind;
  /** Display name of a user character or of a renamed built-in; null for built-ins still named by their id. */
  name: string | null;
  /** True for a built-in the user saved over. */
  overridden: boolean;
}

export interface BehaviorSettings {
  start_engine_on_launch: boolean;
  /** With `start_engine_on_launch`: keep the engine off at launch if it was stopped when the app closed. */
  resume_engine_state: boolean;
  /** Start with Windows, hidden in the tray. */
  launch_at_login: boolean;
  close_to_tray: boolean;
  start_minimized: boolean;
  /** Silence the soundboard on the virtual mic while the mic is muted (app or device). */
  silence_soundboard_when_muted: boolean;
}

export type BehaviorPatch = Partial<BehaviorSettings>;

export interface AppInfo {
  version: string;
}

/** Something the user should hear about that did not come from a command. */
export interface AppNotice {
  id: number;
  code: Open<
    | "settings_recovered"
    | "settings_newer_version"
    | "settings_unreadable"
    | "settings_unavailable"
    | "engine_autostart_failed"
    | "launch_at_login_failed"
    | "action_failed"
  >;
  backup_path: string | null;
  reason: string | null;
  error: ServiceError | null;
}

export const DEFAULT_AUDIO_SETTINGS: AudioSettings = {
  capture_device_id: null,
  cable_device_id: null,
  monitor_device_id: null,
  monitor_enabled: false,
  monitor_gain_db: 0,
  feedback_auto_duck: true,
  input_gain_db: 0,
  preset: null,
  character: "none",
  fx_enabled: true,
};

export const DEFAULT_BEHAVIOR: BehaviorSettings = {
  start_engine_on_launch: true,
  resume_engine_state: true,
  launch_at_login: false,
  close_to_tray: true,
  start_minimized: false,
  silence_soundboard_when_muted: false,
};

/* -------------------------------- Voice FX & shortcuts -------------------------------- */

export type ShortcutAction =
  | "toggle_engine"
  | "toggle_mute"
  | "toggle_hw_mute"
  | "toggle_monitor"
  | "toggle_stream_mode"
  | "next_preset"
  | "prev_preset"
  | "toggle_fx"
  | "hold_fx"
  | "next_character"
  | "prev_character"
  | "radio_ptt"
  | "bleep"
  | "stop_all_sounds";

export const SHORTCUT_ACTIONS: readonly ShortcutAction[] = [
  "toggle_engine",
  "toggle_mute",
  "toggle_hw_mute",
  "toggle_monitor",
  "toggle_stream_mode",
  "next_preset",
  "prev_preset",
  "toggle_fx",
  "hold_fx",
  "next_character",
  "prev_character",
  "radio_ptt",
  "bleep",
  "stop_all_sounds",
];

export interface ShortcutBindings {
  toggle_engine: string | null;
  toggle_mute: string | null;
  toggle_hw_mute: string | null;
  toggle_monitor: string | null;
  toggle_stream_mode: string | null;
  next_preset: string | null;
  prev_preset: string | null;
  toggle_fx: string | null;
  hold_fx: string | null;
  next_character: string | null;
  prev_character: string | null;
  radio_ptt: string | null;
  bleep: string | null;
  stop_all_sounds: string | null;
  modules: Record<string, string>;
  presets: Record<string, string>;
  characters: Record<string, string>;
}

export interface ShortcutsState {
  bindings: ShortcutBindings;
  /** Registration warnings by core action, `module:<id>`, `preset:<id>`, `character:<id>`, or `sound:<id>`. */
  warnings: Partial<Record<string, string>>;
}

export const DEFAULT_SHORTCUT_BINDINGS: ShortcutBindings = {
  toggle_engine: null,
  toggle_mute: null,
  toggle_hw_mute: null,
  toggle_monitor: null,
  toggle_stream_mode: null,
  next_preset: null,
  prev_preset: null,
  toggle_fx: "Ctrl+Shift+F11",
  hold_fx: "Ctrl+Shift+F12",
  next_character: "Ctrl+Shift+F10",
  prev_character: "Ctrl+Shift+F9",
  radio_ptt: null,
  bleep: null,
  stop_all_sounds: null,
  modules: {},
  presets: {},
  characters: {},
};

/** Returns a deep copy of `bindings` including its dynamic target maps. */
export function cloneShortcutBindings(
  bindings: ShortcutBindings = DEFAULT_SHORTCUT_BINDINGS,
): ShortcutBindings {
  return {
    ...bindings,
    modules: { ...(bindings.modules ?? {}) },
    presets: { ...(bindings.presets ?? {}) },
    characters: { ...(bindings.characters ?? {}) },
  };
}

export const DEFAULT_SHORTCUTS_STATE: ShortcutsState = {
  bindings: cloneShortcutBindings(DEFAULT_SHORTCUT_BINDINGS),
  warnings: {},
};

/* ---------------------------------------- Soundboard ---------------------------------------- */

/**
 * `loading`: being analysed; `ready`: in memory; `on_demand`: a long sound that is known but not in
 * memory (pressing it loads it first); `preparing`: a long sound being decoded because it was
 * pressed (it plays as soon as it is ready; pressing it again cancels); `unavailable`: see `error`.
 */
export type SoundState = "loading" | "ready" | "on_demand" | "preparing" | "unavailable";
export type SoundMode = "one_shot" | "loop" | "toggle";
export type SoundColour = "accent" | "red" | "orange" | "yellow" | "green" | "blue" | "purple";

export const SOUND_MODES: readonly SoundMode[] = ["one_shot", "loop", "toggle"];
export const SOUND_COLOURS: readonly SoundColour[] = ["accent", "red", "orange", "yellow", "green", "blue", "purple"];

export interface SoundInfo {
  id: string;
  name: string;
  path: string;
  state: SoundState;
  /** Longer than 60 s: loads on demand and is released from memory after 10 minutes unused. */
  long: boolean;
  /** Error code (`audio.sound_*`) when `state` is `unavailable`. */
  error: string | null;
  duration_ms: number | null;
  /** Linear gain, 0..4 (1 is unity). */
  volume: number;
  trim_start_ms: number;
  /** `null` plays to the end of the file. */
  trim_end_ms: number | null;
  mode: SoundMode;
  colour: Open<SoundColour>;
  shortcut: string | null;
  /** Peaks 0..1 of up to 200 slices of the file; empty until the file was analysed. */
  overview: number[];
}

export interface RejectedSound {
  path: string;
  code: string;
  message: string;
}

export interface AddOutcome {
  added: SoundInfo[];
  rejected: RejectedSound[];
}

export interface SoundShortcutOutcome {
  sound: SoundInfo;
  /** Why the operating system refused the hotkey (the binding itself is kept). */
  warning: string | null;
}

export interface SoundboardMix {
  /** Linear gain of the soundboard on the cable, 0..4. */
  cable_volume: number;
  /** Linear gain of the soundboard in the headphones, 0..4. */
  monitor_volume: number;
  monitor_enabled: boolean;
  duck_enabled: boolean;
  /** How much the voice is lowered while a sound plays, 0..40 dB. */
  duck_depth_db: number;
}

export interface PlaybackInfo {
  id: string;
  /** Time played since the trim start. */
  position_ms: number;
  /** Time between the trim start and the trim end. */
  length_ms: number;
}

export interface PlaybackState {
  playing: PlaybackInfo[];
}

export const MAX_SOUND_VOLUME = 4;
export const MAX_DUCK_DEPTH_DB = 40;
export const MAX_SOUND_NAME_CHARS = 64;

/** Availability of an imported impulse response in the convolution reverb library. */
export type ImpulseResponseStatus = "ready" | "missing" | "unreadable";

/** One impulse response in the convolution reverb library. */
export interface ImpulseResponseInfo {
  id: string;
  /** The imported file's name without its extension. */
  name: string;
  /** Length used by the effect (after trimming and the 6 s cap), in seconds. */
  duration_s: number | null;
  status: ImpulseResponseStatus;
}

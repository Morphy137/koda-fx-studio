// Types mirroring the serialised Rust structs of `fs-core-service` and `fs-audio-engine`.
// Enums are tolerant: unknown variants from a newer backend are plain strings.

/** A string union that still accepts values this UI version does not know about. */
export type Open<Known extends string> = Known | (string & {});

export type DeviceFlow = Open<"capture" | "render">;
export type DeviceKind = Open<"k688" | "virtual_cable" | "other">;
export type StreamMode = Open<"exclusive" | "shared" | "shared_fallback">;
export type EngineState = Open<"starting" | "running" | "failed" | "stopped">;

export interface AudioDevice {
  id: string;
  name: string;
  flow: DeviceFlow;
  is_default: boolean;
  kind: DeviceKind;
}

/** `None` device ids (null) mean automatic choice. */
export interface AudioSettings {
  capture_device_id: string | null;
  cable_device_id: string | null;
  monitor_device_id: string | null;
  monitor_enabled: boolean;
  monitor_gain_db: number;
  input_gain_db: number;
  /** Id of the factory preset the chain still matches; null once edited by hand. */
  preset: string | null;
}

export interface StreamInfo {
  role: string;
  device_id: string;
  device_name: string;
  mode: StreamMode;
  sample_rate: number;
  channels: number;
  sample_format: string;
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
  stream: string;
  hresult: number;
  description: string;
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
}

/** Voice chain meters; sent only while the engine runs. */
export interface ChainMeters {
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
  running: boolean;
  engine: EngineStatus | null;
  settings: AudioSettings;
  meters: ChainMeters | null;
}

/** An engine event: tagged by `type`, with variant-specific extra fields. */
export interface AudioEvent {
  type: string;
  [field: string]: unknown;
}

/** Error returned by every audio command. */
export interface ServiceError {
  code: string;
  message: string;
}

export const DEFAULT_AUDIO_SETTINGS: AudioSettings = {
  capture_device_id: null,
  cable_device_id: null,
  monitor_device_id: null,
  monitor_enabled: false,
  monitor_gain_db: 0,
  input_gain_db: 0,
  preset: null,
};

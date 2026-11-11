// Thin typed layer over the Tauri commands and events of the audio service.
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type {
  AudioDevice,
  AudioEvent,
  AudioSettings,
  AudioSnapshot,
  ServiceError,
} from "./types";

export const SNAPSHOT_EVENT = "audio://snapshot";
export const ENGINE_EVENT = "audio://event";

const UNKNOWN_ERROR_CODE = "audio.unknown";

export const audioApi = {
  listDevices: () => invoke<AudioDevice[]>("audio_list_devices"),
  start: () => invoke<AudioSnapshot>("audio_start"),
  stop: () => invoke<AudioSnapshot>("audio_stop"),
  snapshot: () => invoke<AudioSnapshot>("audio_snapshot"),
  applySettings: (settings: AudioSettings) =>
    invoke<AudioSettings>("audio_apply_settings", { settings }),
  setMonitorEnabled: (enabled: boolean) =>
    invoke<AudioSettings>("audio_set_monitor_enabled", { enabled }),
  setMonitorGainDb: (gainDb: number) =>
    invoke<AudioSettings>("audio_set_monitor_gain_db", { gainDb }),
  setInputGainDb: (gainDb: number) =>
    invoke<AudioSettings>("audio_set_input_gain_db", { gainDb }),
};

export function onSnapshot(handler: (snapshot: AudioSnapshot) => void): Promise<UnlistenFn> {
  return listen<AudioSnapshot>(SNAPSHOT_EVENT, (event) => handler(event.payload));
}

export function onEngineEvent(handler: (event: AudioEvent) => void): Promise<UnlistenFn> {
  return listen<AudioEvent>(ENGINE_EVENT, (event) => handler(event.payload));
}

/** Normalises anything thrown by `invoke` into a `ServiceError`. */
export function toServiceError(error: unknown): ServiceError {
  if (typeof error === "object" && error !== null && "code" in error) {
    const { code, message } = error as Partial<ServiceError>;
    return { code: String(code), message: String(message ?? "") };
  }
  return { code: UNKNOWN_ERROR_CODE, message: String(error) };
}

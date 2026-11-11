// Svelte 5 runes store for the audio panel: backend state, local control values, errors.
import type { UnlistenFn } from "@tauri-apps/api/event";
import { audioApi, onEngineEvent, onParams, onSnapshot, toServiceError } from "./api";
import { ChainStore } from "./chain.svelte";
import { createThrottle, SLIDER_SEND_INTERVAL_MS } from "./throttle";
import {
  DEFAULT_AUDIO_SETTINGS,
  type AudioDevice,
  type AudioEvent,
  type AudioSettings,
  type AudioSnapshot,
  type ServiceError,
} from "./types";

/** Number of recent engine events kept for display. */
const MAX_RECENT_EVENTS = 5;

type DeviceSelection = "capture_device_id" | "cable_device_id" | "monitor_device_id";

export class AudioStore {
  snapshot = $state<AudioSnapshot | null>(null);
  devices = $state<AudioDevice[]>([]);
  /** Control values shown by the UI; seeded from the backend, then owned locally. */
  settings = $state<AudioSettings>({ ...DEFAULT_AUDIO_SETTINGS });
  error = $state<ServiceError | null>(null);
  busy = $state(false);
  recentEvents = $state<AudioEvent[]>([]);
  /** The voice chain: parameters, presets and the equaliser curve. */
  chain = new ChainStore((action) => this.#guard(action));

  #unlisteners: UnlistenFn[] = [];
  #disposed = false;
  #settingsSeeded = false;

  #sendMonitorGain = createThrottle(
    (value: number) => this.#guard(() => audioApi.setMonitorGainDb(value)),
    SLIDER_SEND_INTERVAL_MS,
  );

  get running(): boolean {
    return this.snapshot?.running ?? false;
  }

  /** Subscribes to backend events and loads the initial state. */
  async init(): Promise<void> {
    await this.#subscribe();
    await Promise.all([this.refreshDevices(), this.#loadSnapshot(), this.chain.init()]);
  }

  /** Unsubscribes every backend listener. */
  dispose(): void {
    this.#disposed = true;
    this.#unlisteners.forEach((unlisten) => unlisten());
    this.#unlisteners = [];
  }

  async refreshDevices(): Promise<void> {
    await this.#guard(async () => {
      this.devices = await audioApi.listDevices();
    });
  }

  async toggleEngine(): Promise<void> {
    await this.#runBusy(async () => {
      this.#acceptSnapshot(this.running ? await audioApi.stop() : await audioApi.start());
    });
  }

  /** Selects a device (null = automatic); a running engine restarts. */
  async selectDevice(field: DeviceSelection, deviceId: string | null): Promise<void> {
    this.settings = { ...this.settings, [field]: deviceId };
    await this.#runBusy(async () => {
      try {
        // The backend owns the voice chain; send it the latest known settings, not a stale copy.
        const latest = this.snapshot?.settings ?? this.settings;
        await audioApi.applySettings({ ...latest, [field]: deviceId });
      } catch (error) {
        await this.#loadSnapshot();
        this.#seedSettingsFromBackend();
        throw error;
      }
    });
  }

  async setMonitorEnabled(enabled: boolean): Promise<void> {
    this.settings = { ...this.settings, monitor_enabled: enabled };
    await this.#guard(() => audioApi.setMonitorEnabled(enabled));
  }

  setMonitorGainDb(gainDb: number): void {
    this.settings = { ...this.settings, monitor_gain_db: gainDb };
    this.#sendMonitorGain(gainDb);
  }

  dismissError(): void {
    this.error = null;
  }

  async #subscribe(): Promise<void> {
    const listeners = await Promise.all([
      onSnapshot((snapshot) => this.#acceptSnapshot(snapshot)),
      onEngineEvent((event) => this.#recordEvent(event)),
      onParams((values) => this.chain.acceptValues(values)),
    ]);
    if (this.#disposed) {
      listeners.forEach((unlisten) => unlisten());
      return;
    }
    this.#unlisteners.push(...listeners);
  }

  async #loadSnapshot(): Promise<void> {
    await this.#guard(async () => {
      this.#acceptSnapshot(await audioApi.snapshot());
    });
  }

  #acceptSnapshot(snapshot: AudioSnapshot): void {
    this.snapshot = snapshot;
    if (this.#settingsSeeded) return;
    this.#seedSettingsFromBackend();
  }

  #seedSettingsFromBackend(): void {
    if (!this.snapshot) return;
    this.settings = { ...this.snapshot.settings };
    this.#settingsSeeded = true;
  }

  #recordEvent(event: AudioEvent): void {
    this.recentEvents = [event, ...this.recentEvents].slice(0, MAX_RECENT_EVENTS);
  }

  async #runBusy(action: () => Promise<void>): Promise<void> {
    this.busy = true;
    try {
      await this.#guard(action);
    } finally {
      this.busy = false;
    }
  }

  /** Runs a backend call and records its failure instead of throwing; true on success. */
  async #guard(action: () => Promise<unknown>): Promise<boolean> {
    try {
      await action();
      this.error = null;
      return true;
    } catch (error) {
      this.error = toServiceError(error);
      return false;
    }
  }
}

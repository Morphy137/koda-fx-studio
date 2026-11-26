// Engine store: the 30 Hz snapshot of the audio engine and the commands that act on it.
//
// How to read it without render storms
// - `snapshot` is `$state.raw`: it is replaced as a whole ~30 times per second while the engine
//   runs (2 Hz when stopped). Do not read it in a screen's top-level `$derived` that builds large
//   trees. Read the narrow getters instead (`running`, `muted`, `inputRmsDb`, ...): a `$derived`
//   of a primitive only notifies its readers when the value really changes.
// - Meters are plain getters too (`inputPeakDb`, `outputRmsDb`, `momentaryLufs`, `meters`...).
//   Pass them straight into a canvas component prop (`<LevelMeter rmsDb={engine.inputRmsDb} />`):
//   only that prop's tiny effect runs per frame, nothing re-renders.
// - Spectrum and waveform frames do not live here; see `visual.svelte.ts`.
import { audioApi, onEngineEvent, onSnapshot } from "./api";
import type { UnlistenFn } from "./backend";
import { attempt, guarded, reportError } from "./errors";
import { loweredMonitorDb, monitorOutputRisk } from "./feedback.js";
import { eventLabel } from "./labels";
import { createReleaseHold, micMuteState } from "./mic-mute.js";
import { createThrottle, SLIDER_SEND_INTERVAL_MS } from "./throttle";
import {
  DEFAULT_AUDIO_SETTINGS,
  type AudioDevice,
  type AudioEvent,
  type AudioSettings,
  type AudioSnapshot,
  type SnapshotUpdate,
  type StreamMode,
} from "./types";
import { visual } from "./visual.svelte";
import { linearToDb } from "$lib/ui/audio/scales";
import { toast } from "$lib/ui/toast/toast.svelte";

/** Engine events kept for the diagnostics log. */
const MAX_LOGGED_EVENTS = 24;
/** Level reported for silence, in dBFS. */
export const SILENCE_FLOOR_DB = -120;
/** Value of `EngineStatus.state` while the engine runs. */
export const RUNNING_STATE = "running";
/** Cable mode that keeps the voice out of screen-share audio capture. */
export const EXCLUSIVE_MODE: StreamMode = "exclusive";
/** Engine events worth a toast; the others only show in the diagnostics log. */
const TOASTED_EVENTS = new Set(["stream_error", "device_lost", "cable_fell_back_to_shared"]);

export type DeviceField = "capture_device_id" | "cable_device_id" | "monitor_device_id";

export interface LoggedEvent {
  id: number;
  /** `Date.now()` when the event arrived. */
  at: number;
  event: AudioEvent;
}

export class EngineStore {
  #snapshot = $state.raw<AudioSnapshot | null>(null);
  /** Control values shown by the UI (device choice, monitor): seeded once, then owned locally. */
  #settings = $state<AudioSettings>({ ...DEFAULT_AUDIO_SETTINGS });
  #seeded = false;
  #eventId = 0;
  #unlisteners: UnlistenFn[] = [];
  #disposed = false;
  #sendMonitorGain = createThrottle(
    (gainDb: number) => guarded(() => audioApi.setMonitorGainDb(gainDb)),
    SLIDER_SEND_INTERVAL_MS,
  );

  devices = $state.raw<AudioDevice[]>([]);
  /** Recent engine events, newest first. */
  events = $state.raw<LoggedEvent[]>([]);
  /** True while a start/stop or device change is in flight. */
  busy = $state(false);
  /** True once the first snapshot arrived. */
  loaded = $state(false);

  /** The latest snapshot. Prefer the narrow getters below. */
  get snapshot(): AudioSnapshot | null {
    return this.#snapshot;
  }

  /** Device and monitor settings as the controls show them. */
  get settings(): AudioSettings {
    return this.#settings;
  }

  running = $derived(this.#snapshot?.running ?? false);
  muted = $derived(this.#snapshot?.muted ?? false);
  engineState = $derived(this.#snapshot?.engine?.state ?? null);
  /** The engine crashed and is being rebuilt automatically; null otherwise. */
  recovery = $derived(this.#snapshot?.recovery ?? null);
  /** The microphone's own mute is on; only reported for models known to expose it. */
  hardwareMuted = $derived(this.#snapshot?.engine?.hardware_muted ?? false);
  /** The device mute as the UI shows it: appears at once, disappears after a short hold. */
  hardwareMutedStable = $state(false);
  /** The app's mute and the device's folded into one: "live", "app", "device" or "both". */
  micMuteState = $derived(micMuteState(this.muted, this.hardwareMutedStable));
  #deviceMuteHold = createReleaseHold((shown) => {
    this.hardwareMutedStable = shown;
  });
  engine = $derived(this.#snapshot?.engine ?? null);
  /** Chain meters; a new object every frame, so read it only inside small expressions. */
  meters = $derived(this.#snapshot?.meters ?? null);
  chainOrder = $derived(this.#snapshot?.chain_order ?? []);

  cableMode = $derived(this.#snapshot?.engine?.cable?.mode ?? null);
  captureMode = $derived(this.#snapshot?.engine?.capture?.mode ?? null);
  monitorMode = $derived(this.#snapshot?.engine?.monitor?.mode ?? null);
  /** The cable is open but not exclusively: screen sharing may duplicate the voice. */
  cableNotExclusive = $derived(
    this.running && this.cableMode !== null && this.cableMode !== EXCLUSIVE_MODE,
  );
  isRunning = $derived(this.engineState === RUNNING_STATE);
  reconnections = $derived(this.#snapshot?.engine?.reconnections ?? 0);
  /** The live feedback warning raised by the engine. */
  feedback = $derived(this.#snapshot?.engine?.feedback ?? null);
  monitorAvailability = $derived(this.#snapshot?.engine?.monitor_availability ?? null);

  inputPeakDb = $derived(linearToDb(this.#snapshot?.engine?.input.peak ?? 0, SILENCE_FLOOR_DB));
  inputRmsDb = $derived(linearToDb(this.#snapshot?.engine?.input.rms ?? 0, SILENCE_FLOOR_DB));
  outputPeakDb = $derived(linearToDb(this.#snapshot?.engine?.output.peak ?? 0, SILENCE_FLOOR_DB));
  outputRmsDb = $derived(linearToDb(this.#snapshot?.engine?.output.rms ?? 0, SILENCE_FLOOR_DB));
  momentaryLufs = $derived(this.#snapshot?.meters?.momentary_lufs ?? -70);
  shortTermLufs = $derived(this.#snapshot?.meters?.short_term_lufs ?? -70);

  captureDevices = $derived(this.devices.filter((device) => device.flow === "capture"));
  renderDevices = $derived(this.devices.filter((device) => device.flow === "render"));
  /** The microphone in use: the open capture stream's device, else the saved choice, else the system default. */
  activeMic = $derived.by(() => {
    const id = this.#snapshot?.engine?.capture?.device_id ?? this.#settings.capture_device_id;
    if (id) return this.captureDevices.find((device) => device.id === id) ?? null;
    return this.captureDevices.find((device) => device.is_default && device.kind === "microphone") ?? null;
  });
  /** The known model of the microphone in use, if it is one. */
  micProfile = $derived(this.activeMic?.profile ?? null);
  /** Why the monitored output may be picked up by the microphone; null when monitoring is off or safe. */
  monitorOutputRisk = $derived(
    monitorOutputRisk({
      devices: this.devices,
      activeMonitorId: this.#snapshot?.engine?.monitor?.device_id,
      monitorDeviceId: this.#settings.monitor_device_id,
      micUsbKey: this.activeMic?.usb_key ?? null,
      // The stream is open for voice and for soundboard monitoring alike.
      monitoring: this.#settings.monitor_enabled || (this.#snapshot?.engine?.monitor_stream_open ?? false),
    }),
  );

  /** Subscribes to backend events and loads the initial state. */
  async init(): Promise<void> {
    this.#disposed = false;
    const listeners = await Promise.all([
      onSnapshot((snapshot) => this.#accept(snapshot)),
      onEngineEvent((event) => this.#record(event)),
    ]);
    if (this.#disposed) {
      listeners.forEach((unlisten) => unlisten());
      return;
    }
    this.#unlisteners = listeners;
    await Promise.all([this.refreshDevices(), this.#loadSnapshot()]);
  }

  dispose(): void {
    this.#disposed = true;
    this.#deviceMuteHold.dispose();
    this.#unlisteners.forEach((unlisten) => unlisten());
    this.#unlisteners = [];
  }

  async refreshDevices(): Promise<void> {
    const devices = await guarded(() => audioApi.listDevices());
    if (devices) this.devices = devices;
  }

  async start(): Promise<void> {
    await this.#runBusy(async () => this.#accept(await audioApi.start()));
  }

  async stop(): Promise<void> {
    await this.#runBusy(async () => this.#accept(await audioApi.stop()));
  }

  async toggleEngine(): Promise<void> {
    if (this.running) await this.stop();
    else await this.start();
  }

  /** Software mute; shown at once, then confirmed by the next snapshot. */
  async setMuted(muted: boolean): Promise<void> {
    this.#patchSnapshot({ muted });
    const result = await attempt(() => audioApi.setMuted(muted));
    if (result.ok) return;
    reportError(result.error);
    await this.#loadSnapshot();
  }

  toggleMuted(): Promise<void> {
    return this.setMuted(!this.muted);
  }

  /** Selects a device (null = automatic); a running engine restarts. */
  async selectDevice(field: DeviceField, deviceId: string | null): Promise<void> {
    const previous = this.#settings;
    const requested = { ...previous, [field]: deviceId };
    this.#settings = requested;
    // The backend owns the chain and the preset: send it the latest settings, not a stale copy.
    const latest = this.#snapshot?.settings ?? previous;
    const outgoing: AudioSettings = {
      ...latest,
      capture_device_id: requested.capture_device_id,
      cable_device_id: requested.cable_device_id,
      monitor_device_id: requested.monitor_device_id,
    };
    this.busy = true;
    const result = await attempt(() => audioApi.applySettings(outgoing));
    this.busy = false;
    if (result.ok) {
      this.#settings = { ...result.value };
      return;
    }
    this.#settings = previous;
    reportError(result.error);
    await this.#loadSnapshot();
  }

  async setMonitorEnabled(enabled: boolean): Promise<void> {
    const previous = this.#settings.monitor_enabled;
    this.#settings.monitor_enabled = enabled;
    const result = await attempt(() => audioApi.setMonitorEnabled(enabled));
    if (result.ok) return;
    this.#settings.monitor_enabled = previous;
    reportError(result.error);
  }

  async setFeedbackAutoDuck(enabled: boolean): Promise<void> {
    const previous = this.#settings.feedback_auto_duck;
    this.#settings.feedback_auto_duck = enabled;
    const result = await attempt(() => audioApi.setFeedbackAutoDuck(enabled));
    if (result.ok) return;
    this.#settings.feedback_auto_duck = previous;
    reportError(result.error);
  }

  /** Dismisses the live feedback warning; the engine brings the monitored voice back. */
  async acknowledgeFeedback(): Promise<void> {
    await guarded(() => audioApi.acknowledgeFeedback());
    await this.#loadSnapshot();
  }

  /** One-click fix: monitoring off, warning cleared. */
  async fixFeedbackByTurningMonitorOff(): Promise<void> {
    await this.setMonitorEnabled(false);
    await this.acknowledgeFeedback();
  }

  /** One-click fix: monitor volume down by a clear step, warning cleared. */
  async fixFeedbackByLoweringMonitor(): Promise<void> {
    this.setMonitorGainDb(loweredMonitorDb(this.#settings.monitor_gain_db));
    await this.acknowledgeFeedback();
  }

  setMonitorGainDb(gainDb: number): void {
    this.#settings.monitor_gain_db = gainDb;
    this.#sendMonitorGain(gainDb);
  }

  async #loadSnapshot(): Promise<void> {
    const snapshot = await guarded(() => audioApi.snapshot());
    if (snapshot) this.#accept(snapshot);
  }

  #accept(update: SnapshotUpdate): void {
    // Periodic events omit what has not changed; keep what is already here.
    const settings = update.settings ?? this.#snapshot?.settings;
    const chain_order = update.chain_order ?? this.#snapshot?.chain_order;
    // A partial event that beat the first full snapshot: that one is on its way.
    if (!settings || !chain_order) return;
    const snapshot: AudioSnapshot = { ...update, settings, chain_order };
    this.#snapshot = snapshot;
    this.#deviceMuteHold.push(snapshot.engine?.hardware_muted ?? false);
    this.loaded = true;
    if (!this.#seeded) {
      this.#seeded = true;
      this.#settings = { ...snapshot.settings };
    }
    visual.reconcile(snapshot.visualizer);
  }

  #patchSnapshot(patch: Partial<AudioSnapshot>): void {
    if (this.#snapshot) this.#snapshot = { ...this.#snapshot, ...patch };
  }

  #record(event: AudioEvent): void {
    this.#eventId += 1;
    this.events = [{ id: this.#eventId, at: Date.now(), event }, ...this.events].slice(0, MAX_LOGGED_EVENTS);
    if (event.type === "devices_changed") void this.refreshDevices();
    if (TOASTED_EVENTS.has(event.type)) toast.warn(eventLabel(event));
  }

  async #runBusy(action: () => Promise<void>): Promise<void> {
    this.busy = true;
    const result = await attempt(action);
    this.busy = false;
    if (!result.ok) reportError(result.error);
  }
}

export const engine = new EngineStore();

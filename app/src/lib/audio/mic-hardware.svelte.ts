// Windows capture level and mute of the active microphone (the device level, ahead of the app's
// software input gain). The backend follows the active capture endpoint and emits
// `mic-hardware://changed` when the level or mute changes, here or from Windows / another app.
import { invoke, listen, type UnlistenFn } from "./backend";
import { attempt, reportError } from "./errors";

export const MIC_HARDWARE_EVENT = "mic-hardware://changed";

export type MicHardwareStatus = "no_device" | "unsupported" | "error" | "ready";

export interface MicHardwareLevel {
  db: number;
  /** Windows' own 0..1 scalar (the percentage in the Sound panel). */
  scalar: number;
  muted: boolean;
  min_db: number;
  max_db: number;
  /** 0 when the device reports no step. */
  step_db: number;
}

export interface MicHardwareView {
  status: MicHardwareStatus;
  endpoint_id: string | null;
  detail: string | null;
  level: MicHardwareLevel | null;
}

/** Finest step the slider offers, whatever the device reports (some report 1/256 dB). */
const MIN_UI_STEP_DB = 0.5;

export class MicHardwareStore {
  view = $state<MicHardwareView | null>(null);

  #unlisten: UnlistenFn | null = null;
  #disposed = false;

  readonly status = $derived(this.view?.status ?? "no_device");
  readonly level = $derived(this.view?.level ?? null);
  /** Slider step: the device's, but never finer than the UI can show. */
  readonly uiStep = $derived(Math.max(this.level?.step_db ?? 0, MIN_UI_STEP_DB));

  async init(): Promise<void> {
    this.#disposed = false;
    const unlisten = await listen<MicHardwareView>(MIC_HARDWARE_EVENT, (view) => (this.view = view));
    if (this.#disposed) {
      unlisten();
      return;
    }
    this.#unlisten = unlisten;
    const initial = await attempt(() => invoke<MicHardwareView>("mic_hardware_get"));
    if (initial.ok) this.view = initial.value;
  }

  dispose(): void {
    this.#disposed = true;
    this.#unlisten?.();
    this.#unlisten = null;
  }

  async setLevelDb(db: number): Promise<void> {
    await this.#apply(() => invoke<MicHardwareView>("mic_hardware_set_level_db", { db }));
  }

  async setMuted(muted: boolean): Promise<void> {
    await this.#apply(() => invoke<MicHardwareView>("mic_hardware_set_muted", { muted }));
  }

  async #apply(command: () => Promise<MicHardwareView>): Promise<void> {
    const result = await attempt(command);
    if (result.ok) this.view = result.value;
    else reportError(result.error);
  }
}

export const micHardware = new MicHardwareStore();

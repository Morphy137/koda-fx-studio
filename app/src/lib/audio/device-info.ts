// Device details and the "controls test" logic of the Device screen (pure, no stores).

export type Connection = "usb" | "bluetooth" | "other";

/** What the active microphone reports about itself; `null` means "not reported", never an error. */
export interface MicDeviceInfo {
  endpoint_id: string;
  name: string;
  manufacturer: string | null;
  model: string | null;
  connection: Connection | null;
  bus: string | null;
  vendor_id: string | null;
  product_id: string | null;
  serial: string | null;
  firmware_revision: string | null;
  sample_rate: number | null;
  channels: number | null;
  bits_per_sample: number | null;
}

const KHZ = 1000;

/** `3142:0068`, or null unless both halves are known. */
export function usbId(info: Pick<MicDeviceInfo, "vendor_id" | "product_id">): string | null {
  return info.vendor_id && info.product_id ? `${info.vendor_id}:${info.product_id}` : null;
}

/** The shared-mode rate as kHz without trailing zeros (`48`, `44.1`). */
export function formatSampleRate(hz: number): string {
  return String(Number((hz / KHZ).toFixed(3)));
}

/* ------------------------------------ controls test ------------------------------------ */

/** Below this the capture is treated as silence. */
export const SIGNAL_FLOOR_DB = -50;
/** The sweet spot of the input gauge (dBFS peak) for a close-miked voice. */
export const GREEN_ZONE_DB: readonly [number, number] = [-24, -12];

export type TouchMuteStage = "idle" | "muted" | "done";

export interface ControlsProgress {
  signal: boolean;
  level: boolean;
  touchMute: TouchMuteStage;
}

export interface ControlsSample {
  peakDb: number;
  hardwareMuted: boolean;
}

export const initialProgress = (): ControlsProgress => ({ signal: false, level: false, touchMute: "idle" });

/** Folds one live reading into the progress. A reading never undoes a check. */
export function advanceProgress(
  progress: ControlsProgress,
  sample: ControlsSample,
  reportsTouchMute: boolean,
): ControlsProgress {
  const audible = !sample.hardwareMuted;
  const signal = progress.signal || (audible && sample.peakDb > SIGNAL_FLOOR_DB);
  const level = progress.level || (audible && sample.peakDb >= GREEN_ZONE_DB[0] && sample.peakDb <= GREEN_ZONE_DB[1]);
  let touchMute = progress.touchMute;
  if (reportsTouchMute) {
    if (touchMute === "idle" && sample.hardwareMuted) touchMute = "muted";
    else if (touchMute === "muted" && !sample.hardwareMuted) touchMute = "done";
  }
  if (signal === progress.signal && level === progress.level && touchMute === progress.touchMute) return progress;
  return { signal, level, touchMute };
}

/** Whether every check that applies to this microphone has passed. */
export function isComplete(progress: ControlsProgress, reportsTouchMute: boolean): boolean {
  return progress.signal && progress.level && (!reportsTouchMute || progress.touchMute === "done");
}

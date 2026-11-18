// Pure helpers for the acoustic-feedback warnings: which output is being monitored, and how far
// the "lower monitor volume" fix goes. No stores, no i18n.

/** How much the one-click fix lowers the monitor volume, in dB. */
export const LOWER_MONITOR_STEP_DB = 12;
export const MIN_MONITOR_DB = -60;

/**
 * The output the monitor plays to: the open stream's device, else the saved choice, else the
 * system default render endpoint (never the virtual cable).
 * @param {{id: string, flow: string, kind: string, is_default: boolean, output_risk?: string | null, usb_key?: string | null}[]} devices
 * @param {string | null | undefined} activeMonitorId
 * @param {string | null | undefined} monitorDeviceId
 */
export function monitorDevice(devices, activeMonitorId, monitorDeviceId) {
  const render = devices.filter((device) => device.flow === 'render');
  const id = activeMonitorId ?? monitorDeviceId;
  if (id) return render.find((device) => device.id === id) ?? null;
  return render.find((device) => device.is_default && device.kind !== 'virtual_cable') ?? null;
}

/**
 * Why the monitored output may be picked up by the microphone, or null when monitoring is off or
 * the output is safe.
 * @param {{devices: Parameters<typeof monitorDevice>[0], activeMonitorId?: string | null, monitorDeviceId?: string | null, micUsbKey?: string | null, monitoring: boolean}} input
 * @returns {string | null}
 */
export function monitorOutputRisk({ devices, activeMonitorId = null, monitorDeviceId = null, micUsbKey = null, monitoring }) {
  if (!monitoring) return null;
  const output = monitorDevice(devices, activeMonitorId, monitorDeviceId);
  if (!output) return null;
  // The output really is the microphone's own device (its headphone jack): same USB device.
  if (micUsbKey && output.usb_key === micUsbKey) return 'mic_device';
  return output.output_risk ?? null;
}

/** The monitor volume after the "lower" fix. @param {number} currentDb */
export function loweredMonitorDb(currentDb) {
  return Math.max(MIN_MONITOR_DB, currentDb - LOWER_MONITOR_STEP_DB);
}

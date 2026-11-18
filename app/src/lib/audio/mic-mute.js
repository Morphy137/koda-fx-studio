// The microphone's mute, as the title bar shows it: the app's software mute and the device's
// own (hardware) mute folded into one state, with the device flag debounced so a brief
// flicker never makes the chip pop in and out.

/** How long the device mute must stay off before the UI believes it. */
export const DEVICE_MUTE_RELEASE_HOLD_MS = 400;

/**
 * @param {boolean} app The app's software mute.
 * @param {boolean} device The microphone's own mute.
 * @returns {'live' | 'app' | 'device' | 'both'}
 */
export function micMuteState(app, device) {
  if (app && device) return 'both';
  if (app) return 'app';
  if (device) return 'device';
  return 'live';
}

/**
 * True while nobody can hear the microphone, whichever mute is responsible.
 * @param {string} state
 */
export function isSilenced(state) {
  return state !== 'live';
}

/**
 * Shows a raised flag at once and lowers it only after it stayed down for `holdMs`.
 * @param {(shown: boolean) => void} onChange
 * @param {number} [holdMs]
 * @param {{setTimeout: typeof setTimeout, clearTimeout: typeof clearTimeout}} [timers]
 */
export function createReleaseHold(onChange, holdMs = DEVICE_MUTE_RELEASE_HOLD_MS, timers = { setTimeout: (fn, ms) => setTimeout(fn, ms), clearTimeout: (id) => clearTimeout(id) }) {
  let shown = false;
  /** @type {any} */
  let pending = null;
  const cancel = () => {
    if (pending !== null) timers.clearTimeout(pending);
    pending = null;
  };
  return {
    /** @param {boolean} raw */
    push(raw) {
      if (raw) {
        cancel();
        if (!shown) { shown = true; onChange(true); }
        return;
      }
      if (!shown || pending !== null) return;
      pending = timers.setTimeout(() => {
        pending = null;
        shown = false;
        onChange(false);
      }, holdMs);
    },
    dispose: cancel,
  };
}

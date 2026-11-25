// Pure decisions of the first-run wizard: which screen to show, how the guided VB-Cable install
// moves, where the quick setup goes next and what the room measurement suggests. No stores, no
// i18n, no backend: the store in `first-run.svelte.ts` feeds these and acts on the result.

/** @typedef {import('./types').FirstRunStatus} FirstRunStatus */
/** @typedef {import('./types').FirstRunState} FirstRunState */
/** @typedef {import('./types').FirstRunStage} FirstRunStage */
/** @typedef {import('./types').QuickSetupStep} QuickSetupStep */
/** @typedef {import('./types').PackCandidate} PackCandidate */

export const STAGES = /** @type {const} */ (['components', 'quick_setup', 'tour', 'done']);
export const QUICK_STEPS = /** @type {const} */ (['mic', 'noise', 'preset', 'apps']);

/**
 * Screens of the components check, in the order they block: VB-Cable first (it may need a
 * restart, the longest wait), then a microphone. `ready` lets the user through. A restart the
 * backend recorded as pending (`state.cable === 'reboot_pending'`) is shown even when the
 * endpoints are already listed: after a fresh install they may not work until Windows restarts.
 * @typedef {'checking' | 'cable_missing' | 'cable_reboot' | 'cable_stale' | 'no_mic' | 'ready'} ComponentsScreen
 */

/** @param {FirstRunStatus | null} status @returns {ComponentsScreen} */
export function componentsScreen(status) {
  if (!status) return 'checking';
  const { state, components } = status;
  if (state.cable !== 'skipped') {
    const restartPending = components.cable === 'needs_reboot' || state.cable === 'reboot_pending';
    if (restartPending) return status.reboot_did_not_help ? 'cable_stale' : 'cable_reboot';
    if (components.cable !== 'ready') return 'cable_missing';
  }
  if (components.microphones === 0) return 'no_mic';
  return 'ready';
}

/**
 * Whether "continue without restarting" can be offered: a restart is pending but the cable's
 * endpoints are already listed.
 * @param {FirstRunStatus | null} status
 */
export function canSkipRestart(status) {
  return status?.state.cable === 'reboot_pending' && status.components.cable === 'ready';
}

/** Whether the first check found everything, so the components step is passed silently. */
/** @param {FirstRunStatus | null} status */
export function passesStraightThrough(status) {
  return componentsScreen(status) === 'ready' && status?.components.cable === 'ready' && status.components.outputs > 0;
}

/** @param {FirstRunStage} stage @returns {FirstRunStage} */
export function nextStage(stage) {
  const index = STAGES.indexOf(stage);
  return STAGES[Math.min(index + 1, STAGES.length - 1)] ?? 'done';
}

/** @param {QuickSetupStep} step @returns {QuickSetupStep | null} null after the last step */
export function nextQuickStep(step) {
  const index = QUICK_STEPS.indexOf(step);
  return index < 0 || index === QUICK_STEPS.length - 1 ? null : QUICK_STEPS[index + 1];
}

/** @param {QuickSetupStep} step @returns {QuickSetupStep | null} null before the first step */
export function prevQuickStep(step) {
  const index = QUICK_STEPS.indexOf(step);
  return index <= 0 ? null : QUICK_STEPS[index - 1];
}

/**
 * What to start when the window is shown: the wizard while the setup is unfinished, the tour when
 * only the tour is left, nothing otherwise or while hidden (a launch at sign-in starts hidden and
 * the flow waits for the window to be shown) or after the user chose "later" in this session.
 * @param {FirstRunState | null} state
 * @param {{visible: boolean, postponed: boolean}} context
 * @returns {'wizard' | 'tour' | null}
 */
export function autoStart(state, { visible, postponed }) {
  if (!state || !visible || postponed) return null;
  if (state.stage === 'components' || state.stage === 'quick_setup') return 'wizard';
  if (state.stage === 'tour' && !state.tour_done) return 'tour';
  return null;
}

/* --------------------------------- guided VB-Cable install --------------------------------- */

/**
 * @typedef {'intro' | 'waiting' | 'found' | 'installing' | 'reboot' | 'installed'} InstallPhase
 * @typedef {{phase: InstallPhase, pack: PackCandidate | null, notice: string | null}} InstallState
 * @typedef {{type: 'open_page'} | {type: 'pack_found', pack: PackCandidate} | {type: 'picked', path: string}
 *   | {type: 'start'} | {type: 'result', result: import('./types').InstallResult} | {type: 'error', code: string}
 *   | {type: 'back'}} InstallEvent
 */

/** @param {import('./types').AttemptOutcome | null} [lastAttempt] @returns {InstallState} */
export function initialInstall(lastAttempt = null) {
  return { phase: 'intro', pack: null, notice: lastAttempt ? `attempt_${lastAttempt}` : null };
}

/**
 * The guided install as a small state machine. `notice` names what to tell the user about the
 * last thing that went wrong (UAC declined, setup cancelled, a `setup.*` error code).
 * @param {InstallState} state @param {InstallEvent} event @returns {InstallState}
 */
export function installReducer(state, event) {
  switch (event.type) {
    case 'open_page':
      return state.phase === 'installing' ? state : { ...state, phase: state.pack ? 'found' : 'waiting' };
    case 'pack_found':
      // Polling must not override a pack the user picked, nor an install in progress.
      if (state.phase === 'installing' || state.phase === 'found') return state;
      return { ...state, phase: 'found', pack: event.pack };
    case 'picked':
      if (state.phase === 'installing') return state;
      return { phase: 'found', pack: { path: event.path, modified_unix: 0, size: 0 }, notice: null };
    case 'start':
      return state.pack ? { ...state, phase: 'installing', notice: null } : state;
    case 'result':
      if (event.result === 'installed') return { ...state, phase: 'installed', notice: null };
      if (event.result === 'reboot_needed') return { ...state, phase: 'reboot', notice: null };
      return { ...state, phase: 'found', notice: `attempt_${event.result}` };
    case 'error':
      return { ...state, phase: state.pack ? 'found' : 'waiting', notice: event.code };
    case 'back':
      return { phase: 'intro', pack: state.pack, notice: null };
    default:
      return state;
  }
}

/** File name of a path, for display. @param {string} path */
export function fileName(path) {
  return path.split(/[\\/]/).filter(Boolean).pop() ?? path;
}

/* -------------------------------------- room noise -------------------------------------- */

/** Floors at or below this are a quiet room, in dBFS. */
const QUIET_FLOOR_DB = -60;
/** Floors above this are a noisy room. */
const NOISY_FLOOR_DB = -45;
/** Gate threshold above the floor when the gate's own learned value is unknown. */
const GATE_MARGIN_DB = 8;
const GATE_THRESHOLD_RANGE_DB = /** @type {const} */ ([-80, -20]);
const DENOISE_BY_LEVEL = { quiet: 30, moderate: 50, noisy: 100 };

/**
 * The noise floor of a measurement: the 20th percentile of the levels (dBFS), robust to a cough.
 * @param {number[]} levelsDb @returns {number | null}
 */
export function noiseFloor(levelsDb) {
  const finite = levelsDb.filter((value) => Number.isFinite(value)).sort((a, b) => a - b);
  if (finite.length === 0) return null;
  return finite[Math.floor((finite.length - 1) * 0.2)];
}

/**
 * Gate and denoise settings for a room. `learnedThresholdDb` is what the gate's "learn silence"
 * set, used when known.
 * @param {number | null} floorDb @param {number | null} [learnedThresholdDb]
 * @returns {{level: 'quiet' | 'moderate' | 'noisy', params: Record<string, number | boolean>} | null}
 */
export function noiseSuggestion(floorDb, learnedThresholdDb = null) {
  if (floorDb === null || !Number.isFinite(floorDb)) return null;
  const level = floorDb <= QUIET_FLOOR_DB ? 'quiet' : floorDb <= NOISY_FLOOR_DB ? 'moderate' : 'noisy';
  const [min, max] = GATE_THRESHOLD_RANGE_DB;
  const threshold =
    learnedThresholdDb !== null && Number.isFinite(learnedThresholdDb)
      ? learnedThresholdDb
      : Math.round(floorDb + GATE_MARGIN_DB);
  return {
    level,
    params: {
      'gate.enabled': true,
      'gate.threshold_db': Math.min(max, Math.max(min, threshold)),
      'denoise.enabled': true,
      'denoise.attenuation_limit_db': DENOISE_BY_LEVEL[level],
    },
  };
}

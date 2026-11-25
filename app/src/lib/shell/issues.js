// Aggregates every ongoing problem the frontend already knows about into one list for the title
// bar. Pure: no stores, no i18n; the component translates `titleKey` / `reasonKey`.
import { destinationOf, findingKey, isNote } from '../screens/mixer/findings.js';

/** @typedef {'info' | 'warn' | 'danger'} IssueSeverity */
/** A one-click fix offered under an issue; `id` names the action the component runs. */
/** @typedef {{id: 'monitor_off' | 'monitor_lower' | 'restart_now' | 'dismiss_cable_reminder', labelKey: string}} IssueFix */
/** `run` names an action the component runs instead of following `href`. */
/** @typedef {{id: string, severity: IssueSeverity, titleKey: string, reasonKey?: string, detail?: string, params?: Record<string, string>, href: string, run?: 'open_setup', fixes?: IssueFix[]}} Issue */

const SEVERITY_RANK = { info: 0, warn: 1, danger: 2 };

/** Where each Stream Safe fix destination lives; Windows-side fixes are explained on the
 * Stream Safe screen. @type {Record<string, string>} */
const FINDING_HREFS = {
  voice: '/voice',
  soundboard: '/soundboard',
  device: '/device',
  windows: '/mixer',
  recording: '/mixer',
  none: '/mixer',
};

const MONITOR_FIXES = /** @type {IssueFix[]} */ ([
  { id: 'monitor_off', labelKey: 'feedback.fix.monitor_off' },
  { id: 'monitor_lower', labelKey: 'feedback.fix.monitor_lower' },
]);
const KNOWN_FEEDBACK_RISKS = new Set(['speakers', 'unknown', 'mic_device']);

/**
 * Feedback problems: a live build-up (danger, with the voice cut or not) and the static risk of
 * monitoring through something the microphone can hear.
 * @param {{risk?: string | null, detected?: boolean, ducked?: boolean} | null | undefined} feedback
 * @returns {Issue[]}
 */
function feedbackIssues(feedback) {
  if (!feedback) return [];
  /** @type {Issue[]} */
  const issues = [];
  if (feedback.detected) {
    issues.push({
      id: 'feedback_live',
      severity: 'danger',
      titleKey: 'feedback.live.title',
      reasonKey: feedback.ducked ? 'feedback.live.body_ducked' : 'feedback.live.body',
      href: '/',
      fixes: MONITOR_FIXES,
    });
  }
  if (feedback.risk) {
    const key = KNOWN_FEEDBACK_RISKS.has(feedback.risk) ? feedback.risk : 'unknown';
    issues.push({
      id: 'feedback_risk',
      severity: 'warn',
      titleKey: 'feedback.risk.title',
      reasonKey: `feedback.risk.${key}`,
      href: '/',
      fixes: MONITOR_FIXES,
    });
  }
  return issues;
}

/**
 * First-run reminders: a restart pending to finish VB-Cable, a skipped VB-Cable (gentle and
 * dismissible) and a setup left for later.
 * @param {{cable?: string, reminderDismissed?: boolean, unfinished?: boolean} | null | undefined} setup
 * @returns {Issue[]}
 */
function setupIssues(setup) {
  if (!setup) return [];
  if (setup.cable === 'reboot_pending') {
    return [{
      id: 'setup_reboot',
      severity: 'warn',
      titleKey: 'setup.issues.reboot.title',
      reasonKey: 'setup.issues.reboot.body',
      href: '/',
      run: 'open_setup',
      fixes: [{ id: 'restart_now', labelKey: 'setup.issues.reboot.restart' }],
    }];
  }
  /** @type {Issue[]} */
  const issues = [];
  if (setup.cable === 'skipped' && !setup.reminderDismissed) {
    issues.push({
      id: 'setup_cable_skipped',
      severity: 'info',
      titleKey: 'setup.issues.skipped.title',
      reasonKey: 'setup.issues.skipped.body',
      href: '/',
      run: 'open_setup',
      fixes: [{ id: 'dismiss_cable_reminder', labelKey: 'setup.issues.skipped.dismiss' }],
    });
  }
  if (setup.unfinished) {
    issues.push({
      id: 'setup_unfinished',
      severity: 'info',
      titleKey: 'setup.issues.unfinished.title',
      reasonKey: 'setup.issues.unfinished.body',
      href: '/',
      run: 'open_setup',
    });
  }
  return issues;
}

const KNOWN_ENGINE_STATES = new Set(['starting', 'reconnecting', 'stopped', 'failed']);

/** @param {string | null | undefined} state @param {boolean} recovering @returns {Issue | null} */
function engineIssue(state, recovering) {
  if (recovering) {
    return {
      id: 'engine',
      severity: 'danger',
      titleKey: 'titlebar.issues.engine_recovering',
      reasonKey: 'titlebar.issues.engine_recovering_reason',
      href: '/device',
    };
  }
  if (!state || state === 'running') return null;
  const key = KNOWN_ENGINE_STATES.has(state) ? state : 'unknown';
  return {
    id: 'engine',
    severity: state === 'failed' ? 'danger' : 'warn',
    titleKey: `titlebar.issues.engine_${key}`,
    reasonKey: `titlebar.issues.engine_${key}_reason`,
    href: state === 'stopped' ? '/' : '/device',
  };
}

/** @param {import('$lib/audio/stream-safe.svelte').StreamSafeFinding} finding @returns {Issue | null} */
function findingIssue(finding) {
  if (isNote(finding) || finding.severity === 'info') return null;
  const key = findingKey(finding);
  return {
    id: `stream_safe:${finding.code}`,
    severity: finding.severity === 'problem' ? 'danger' : 'warn',
    titleKey: `${key}.title`,
    reasonKey: `${key}.body`,
    params: { detail: finding.detail ?? '' },
    href: FINDING_HREFS[destinationOf(finding.action)] ?? '/mixer',
  };
}

/**
 * Active problems, most severe first (order is otherwise kept). Nothing is reported until the
 * engine has reported once, so a cold start does not flash "stopped". `engineRecovering` (a crashed
 * engine being rebuilt automatically) overrides the engine state.
 * @param {{engineLoaded?: boolean, engineState?: string | null, engineRecovering?: boolean, findings?: import('$lib/audio/stream-safe.svelte').StreamSafeFinding[] | null, soundboardError?: string | null, feedback?: {risk?: string | null, detected?: boolean, ducked?: boolean} | null, setup?: {cable?: string, reminderDismissed?: boolean, unfinished?: boolean} | null}} sources
 * @returns {Issue[]}
 */
export function collectIssues({ engineLoaded = true, engineState = null, engineRecovering = false, findings = null, soundboardError = null, feedback = null, setup = null }) {
  /** @type {(Issue | null)[]} */
  const all = [];
  if (engineLoaded) all.push(engineIssue(engineState ?? 'stopped', engineRecovering));
  for (const finding of findings ?? []) all.push(findingIssue(finding));
  if (soundboardError) {
    all.push({ id: 'soundboard_load', severity: 'danger', titleKey: 'soundboard.load_failed', detail: soundboardError, href: '/soundboard' });
  }
  const found = all.filter(/** @returns {issue is Issue} */ (issue) => issue !== null);
  return [...found, ...feedbackIssues(feedback), ...setupIssues(setup)]
    .map((issue, index) => ({ issue, index }))
    .sort((a, b) => SEVERITY_RANK[b.issue.severity] - SEVERITY_RANK[a.issue.severity] || a.index - b.index)
    .map(({ issue }) => issue);
}

/** @param {Issue[]} issues @returns {IssueSeverity | null} */
export function worstSeverity(issues) {
  if (issues.length === 0) return null;
  if (issues.some((issue) => issue.severity === 'danger')) return 'danger';
  return issues.some((issue) => issue.severity === 'warn') ? 'warn' : 'info';
}

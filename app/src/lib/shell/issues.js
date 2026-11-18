// Aggregates every ongoing problem the frontend already knows about into one list for the title
// bar. Pure: no stores, no i18n; the component translates `titleKey` / `reasonKey`.
import { destinationOf, findingKey, isNote } from '../screens/mixer/findings.js';

/** @typedef {'warn' | 'danger'} IssueSeverity */
/** @typedef {{id: string, severity: IssueSeverity, titleKey: string, reasonKey?: string, detail?: string, params?: Record<string, string>, href: string}} Issue */

const SEVERITY_RANK = { warn: 1, danger: 2 };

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

const KNOWN_ENGINE_STATES = new Set(['starting', 'reconnecting', 'stopped', 'failed']);

/** @param {string | null | undefined} state @returns {Issue | null} */
function engineIssue(state) {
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
 * engine has reported once, so a cold start does not flash "stopped".
 * @param {{engineLoaded?: boolean, engineState?: string | null, findings?: import('$lib/audio/stream-safe.svelte').StreamSafeFinding[] | null, soundboardError?: string | null}} sources
 * @returns {Issue[]}
 */
export function collectIssues({ engineLoaded = true, engineState = null, findings = null, soundboardError = null }) {
  /** @type {(Issue | null)[]} */
  const all = [];
  if (engineLoaded) all.push(engineIssue(engineState ?? 'stopped'));
  for (const finding of findings ?? []) all.push(findingIssue(finding));
  if (soundboardError) {
    all.push({ id: 'soundboard_load', severity: 'danger', titleKey: 'soundboard.load_failed', detail: soundboardError, href: '/soundboard' });
  }
  return all
    .filter(/** @returns {issue is Issue} */ (issue) => issue !== null)
    .map((issue, index) => ({ issue, index }))
    .sort((a, b) => SEVERITY_RANK[b.issue.severity] - SEVERITY_RANK[a.issue.severity] || a.index - b.index)
    .map(({ issue }) => issue);
}

/** @param {Issue[]} issues @returns {IssueSeverity | null} */
export function worstSeverity(issues) {
  if (issues.length === 0) return null;
  return issues.some((issue) => issue.severity === 'danger') ? 'danger' : 'warn';
}

// Presentation of Stream Safe findings: rows grouped by where their fix lives, so one
// destination (for example Windows sound settings) gets one button for the whole group.

/** @typedef {import('$lib/audio/stream-safe.svelte').StreamSafeFinding} Finding */
/** @typedef {'voice' | 'soundboard' | 'device' | 'windows' | 'recording' | 'none'} Destination */
/** @typedef {{destination: Destination, severity: Finding['severity'], findings: Finding[]}} FindingGroup */

const SEVERITY_RANK = { info: 0, warning: 1, problem: 2 };

/** @type {Record<string, Destination>} */
const DESTINATIONS = {
  disable_voice_monitor: 'voice',
  disable_soundboard_monitor: 'soundboard',
  retry_exclusive: 'device',
  inspect_cable: 'device',
  use_physical_output: 'windows',
  inspect_output: 'windows',
  // The Listen checkbox lives on the classic Recording tab, not in the Settings app.
  disable_listen: 'recording',
  inspect_listen: 'windows',
};

/** @param {string} action @returns {Destination} */
export function destinationOf(action) {
  return DESTINATIONS[action] ?? 'none';
}

/** A note is informational and asks for nothing the app can check (Listen). It is shown
 * collapsed, not as a row. @param {Finding} finding */
export function isNote(finding) {
  return finding.severity === 'info' && (finding.action === 'inspect_listen' || finding.action === 'none');
}

/** Groups findings by destination, most severe group first; order inside a group is kept.
 * @param {Finding[]} findings @returns {FindingGroup[]} */
export function groupFindings(findings) {
  /** @type {FindingGroup[]} */
  const groups = [];
  for (const finding of findings) {
    const destination = destinationOf(finding.action);
    let group = groups.find(item => item.destination === destination);
    if (!group) {
      group = { destination, severity: finding.severity, findings: [] };
      groups.push(group);
    }
    if (SEVERITY_RANK[finding.severity] > SEVERITY_RANK[group.severity]) group.severity = finding.severity;
    group.findings.push(finding);
  }
  return groups
    .map((group, index) => ({ group, index }))
    .sort((a, b) => SEVERITY_RANK[b.group.severity] - SEVERITY_RANK[a.group.severity] || a.index - b.index)
    .map(({ group }) => group);
}

/** @param {Finding[]} findings */
export function partitionFindings(findings) {
  return { groups: groupFindings(findings.filter(f => !isNote(f))), notes: findings.filter(isNote) };
}

/** i18n prefix of a finding: `<key>.title` and `<key>.body` (the body may use `{detail}`).
 * @param {Finding} finding */
export function findingKey(finding) {
  return `stream_safe.finding.${finding.code.replace(/^stream_safe\./, '')}`;
}

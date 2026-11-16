/** Group identical actions while keeping every finding visible.
 * @param {import('$lib/audio/stream-safe.svelte').StreamSafeFinding[]} findings */
export function groupFindings(findings) {
  /** @type {{action: string, severity: 'info' | 'warning', findings: import('$lib/audio/stream-safe.svelte').StreamSafeFinding[]}[]} */
  const groups = [];
  for (const finding of findings) {
    const destination = (/** @type {string} */ action) => ['disable_voice_monitor', 'disable_soundboard_monitor'].includes(action) ? action : ['inspect_cable', 'retry_exclusive'].includes(action) ? 'device' : 'windows';
    let group = groups.find(item => destination(item.action) === destination(finding.action));
    if (!group) {
      group = { action: finding.action, severity: finding.severity, findings: [] };
      groups.push(group);
    }
    if (finding.severity === 'warning') group.severity = 'warning';
    group.findings.push(finding);
  }
  return groups;
}

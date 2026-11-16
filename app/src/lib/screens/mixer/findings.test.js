// @ts-nocheck
import { test } from 'node:test';
import assert from 'node:assert/strict';
const { groupFindings } = await import('./findings.js').catch(() => ({}));

test('groups different checks that open the same Windows settings destination', () => {
  const groups = groupFindings([
    { code: 'a', action: 'inspect_listen', severity: 'info' },
    { code: 'b', action: 'inspect_output', severity: 'warning' },
    { code: 'c', action: 'use_physical_output', severity: 'warning' },
  ]);
  assert.equal(groups.length, 1);
  assert.equal(groups[0].findings.length, 3);
  assert.equal(groups[0].severity, 'warning');
});

test('groups findings sharing the same destination without losing severity or text', () => {
  const findings = [
    { code: 'a', action: 'use_physical_output', severity: 'warning' },
    { code: 'b', action: 'use_physical_output', severity: 'warning' },
    { code: 'c', action: 'disable_voice_monitor', severity: 'info' },
  ];
  assert.equal(typeof groupFindings, 'function');
  const groups = groupFindings(findings);
  assert.deepEqual(groups.map(group => group.findings.map(item => item.code)), [['a', 'b'], ['c']]);
  assert.equal(groups[0].severity, 'warning');
});

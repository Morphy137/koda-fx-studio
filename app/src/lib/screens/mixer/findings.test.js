// @ts-nocheck
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { findingKey, groupFindings, isNote, partitionFindings } from './findings.js';

test('findings sharing the Windows settings destination get one group and one button', () => {
  const groups = groupFindings([
    { code: 'a', action: 'inspect_output', severity: 'warning' },
    { code: 'b', action: 'use_physical_output', severity: 'problem' },
  ]);
  assert.equal(groups.length, 1);
  assert.equal(groups[0].destination, 'windows');
  assert.equal(groups[0].severity, 'problem');
  assert.deepEqual(groups[0].findings.map(f => f.code), ['a', 'b']);
});

test('Listen enabled opens the Recording tab, apart from the Settings app', () => {
  const groups = groupFindings([
    { code: 'out', action: 'use_physical_output', severity: 'problem' },
    { code: 'listen', action: 'disable_listen', severity: 'problem' },
  ]);
  assert.deepEqual(groups.map(g => g.destination), ['windows', 'recording']);
});

test('groups are ordered problem, warning, info and keep their own rows', () => {
  const groups = groupFindings([
    { code: 'monitor', action: 'disable_voice_monitor', severity: 'info' },
    { code: 'skipped', action: 'none', severity: 'warning' },
    { code: 'cable', action: 'retry_exclusive', severity: 'problem' },
  ]);
  assert.deepEqual(groups.map(g => g.destination), ['device', 'none', 'voice']);
});

test('Listen is a collapsed note, never a row', () => {
  const listen = { code: 'stream_safe.listen_unknown', action: 'inspect_listen', severity: 'info' };
  const monitor = { code: 'stream_safe.voice_monitor', action: 'disable_voice_monitor', severity: 'info' };
  assert.equal(isNote(listen), true);
  assert.equal(isNote(monitor), false);
  const { groups, notes } = partitionFindings([listen, monitor]);
  assert.deepEqual(notes, [listen]);
  assert.deepEqual(groups.map(g => g.destination), ['voice']);
});

test('finding keys strip the code namespace', () => {
  assert.equal(findingKey({ code: 'stream_safe.cable_shared' }), 'stream_safe.finding.cable_shared');
});

// @ts-nocheck
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { createStreamSafeController, fixMonitor, indicatorStatus } from './stream-safe.js';
import { mockSnapshot } from './stream-safe-mock.js';

test('backend failure leaves status unknown, never safe', async () => {
  const states = [];
  const controller = createStreamSafeController({ listen: async () => () => {}, visible: async () => {}, snapshot: async () => { throw Error('offline'); }, toggle: async () => {} }, state => states.push(state));
  await controller.start();
  assert.equal(states.at(-1).status, 'unknown');
  assert.equal(states.at(-1).snapshot, null);
  await controller.stop();
});

test('visibility starts collection and stop cleans up', async () => {
  const calls = []; const states = [];
  const api = { listen: async cb => { calls.push('listen'); return () => calls.push('unlisten'); }, visible: async enabled => calls.push(enabled), snapshot: async () => ({sessions: [], findings: [], stream_mode_active: false}), toggle: async () => {} };
  const controller = createStreamSafeController(api, s => states.push(s));
  await controller.start(); assert.equal(states.at(-1).status, 'observed'); await controller.stop();
  assert.deepEqual(calls, ['listen', true, 'unlisten', false]);
  assert.equal(states.at(-1).status, 'unknown');
});

test('invalid snapshot is unknown', async () => {
  const states = [];
  const api = { listen: async () => () => {}, visible: async () => {}, snapshot: async () => ({}), toggle: async () => {} };
  const controller = createStreamSafeController(api, s => states.push(s));
  await controller.start();
  assert.equal(states.at(-1).status, 'unknown');
});

test('indicator is unknown only without a valid observation', () => {
  assert.equal(indicatorStatus(null), 'unknown');
  assert.equal(indicatorStatus({ findings: {} }), 'unknown');
});

test('indicator ranks problem over warning and ignores info', () => {
  const info = { code: 'stream_safe.listen_unknown', severity: 'info' };
  assert.equal(indicatorStatus({ findings: [] }), 'clear');
  assert.equal(indicatorStatus({ findings: [info] }), 'clear');
  assert.equal(indicatorStatus({ findings: [info, { severity: 'warning' }] }), 'warning');
  assert.equal(indicatorStatus({ findings: [{ severity: 'warning' }, { severity: 'problem' }] }), 'problem');
});

test('monitor fix changes only the selected monitor setting', async () => {
  const calls = [];
  const mix = { monitor_enabled: true, monitor_volume: 0.4, stream_enabled: true };
  const api = { voice: async enabled => calls.push(['voice', enabled]), getMix: async () => mix, setMix: async value => calls.push(['mix', value]) };
  await fixMonitor('disable_voice_monitor', api);
  await fixMonitor('disable_soundboard_monitor', api);
  assert.deepEqual(calls, [['voice', false], ['mix', { ...mix, monitor_enabled: false }]]);
});

test('mock scenarios cover all-clear and every severity', () => {
  const severities = scenario => [...new Set(mockSnapshot(scenario).findings.map(f => f.severity))].sort();
  assert.deepEqual(mockSnapshot('clear').findings.map(f => f.code), ['stream_safe.listen_unknown']);
  assert.equal(indicatorStatus(mockSnapshot('clear')), 'clear');
  assert.deepEqual(severities('warnings'), ['info', 'warning']);
  assert.deepEqual(severities('problems'), ['info', 'problem']);
  assert.deepEqual(severities('all'), ['info', 'problem', 'warning']);
  const unknowns = mockSnapshot('warnings').findings.filter(f => ['stream_safe.communications_unknown', 'stream_safe.sessions_incomplete'].includes(f.code));
  assert.equal(unknowns.length, 2);
  assert.ok(unknowns.every(f => f.detail), 'failed checks explain why');
});

test('mock sessions use friendly names and system sounds on two outputs', () => {
  const snapshot = mockSnapshot('clear', false, 0);
  const systems = snapshot.sessions.filter(s => s.system_sounds);
  assert.equal(systems.length, 2);
  assert.notEqual(systems[0].endpoint_id, systems[1].endpoint_id);
  assert.ok(snapshot.sessions.some(s => s.display_name === 'Google Chrome'));
  assert.notEqual(snapshot.sessions[0].level, mockSnapshot('clear', false, 1).sessions[0].level);
});

test('stream mode removes the monitoring findings from the mock', () => {
  const monitors = mode => mockSnapshot('problems', mode).findings.filter(f => f.code.endsWith('_monitor'));
  assert.equal(monitors(false).length, 2);
  assert.ok(monitors(false).every(f => f.severity === 'info'));
  assert.equal(monitors(true).length, 0);
});

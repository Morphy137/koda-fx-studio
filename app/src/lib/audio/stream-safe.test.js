// @ts-nocheck
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { createStreamSafeController } from './stream-safe.js';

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


test('mock findings reproduce known risks', async () => {
  const { mockSnapshot } = await import('./stream-safe-mock.js');
  assert.deepEqual(mockSnapshot('shared').findings.map(f => f.code), ['stream_safe.cable_shared', 'stream_safe.listen_unknown', 'stream_safe.communications_unknown', 'stream_safe.default_output_unknown']);
  assert.deepEqual(mockSnapshot('unknown').findings.map(f => f.code), ['stream_safe.cable_unknown', 'stream_safe.listen_unknown', 'stream_safe.communications_unknown', 'stream_safe.default_output_unknown']);
});


test('indicator does not claim safety for missing or incomplete data', async () => {
  const { indicatorStatus } = await import('./stream-safe.js');
  assert.equal(indicatorStatus(null), 'unknown');
  assert.equal(indicatorStatus({ cable_mode: 'exclusive', listen: null, communications_virtual: null, default_output_virtual: null, findings: [], sessions_complete: false }), 'unknown');
  assert.equal(indicatorStatus({ cable_mode: 'shared', listen: false, communications_virtual: false, default_output_virtual: false, findings: [{severity:'warning'}], sessions_complete: true }), 'warning');
});


test('mock risk scenario exposes actionable findings and moving levels', async () => {
  const { mockSnapshot } = await import('./stream-safe-mock.js');
  const first = mockSnapshot('all', false, 0);
  assert.deepEqual(first.findings.map(f => f.action), ['retry_exclusive','use_physical_output','use_physical_output','disable_voice_monitor','disable_soundboard_monitor','disable_listen']);
  assert.notEqual(first.sessions[0].level, mockSnapshot('all', false, 1).sessions[0].level);
});


test('monitor fix changes only the selected monitor setting', async () => {
  const { fixMonitor } = await import('./stream-safe.js');
  const calls = [];
  const mix = {monitor_enabled: true, monitor_volume: 0.4, stream_enabled: true};
  const api = {voice: async enabled => calls.push(['voice', enabled]), getMix: async () => mix, setMix: async value => calls.push(['mix', value])};
  await fixMonitor('disable_voice_monitor', api);
  await fixMonitor('disable_soundboard_monitor', api);
  assert.deepEqual(calls, [['voice', false], ['mix', {...mix, monitor_enabled: false}]]);
});


test("malformed observation cannot become a safe indicator", async () => {
  const { indicatorStatus } = await import("./stream-safe.js");
  assert.equal(indicatorStatus({findings: {}}), "unknown");
});

test('monitoring info alone is clear but incomplete observations stay unknown', async () => {
  const { indicatorStatus } = await import('./stream-safe.js');
  const snapshot = { cable_mode: 'exclusive', listen: false, communications_virtual: false, default_output_virtual: false, sessions_complete: true, findings: [{ code: 'stream_safe.voice_monitor', severity: 'info' }] };
  assert.equal(indicatorStatus(snapshot), 'clear');
  assert.equal(indicatorStatus({ ...snapshot, findings: [{ code: 'stream_safe.new_risk', severity: 'info' }] }), 'unknown');
  assert.equal(indicatorStatus({ ...snapshot, listen: null }), 'unknown');
});

test('completed checks can be clear while Listen remains explicitly unknown', async () => {
  const { checksClear } = await import('./stream-safe.js');
  const snapshot = { cable_mode: 'exclusive', listen: null, communications_virtual: false, default_output_virtual: false, sessions_complete: true, findings: [{ code: 'stream_safe.listen_unknown', severity: 'warning' }] };
  assert.equal(checksClear(snapshot), true);
  assert.equal((await import('./stream-safe.js')).indicatorStatus(snapshot), 'unknown');
  assert.equal(checksClear({ ...snapshot, communications_virtual: null }), false);
  assert.equal(checksClear({ ...snapshot, findings: [{ code: 'stream_safe.cable_shared', severity: 'warning' }] }), false);
  assert.equal(checksClear({ ...snapshot, listen: true }), false);
  assert.equal(checksClear({ ...snapshot, listen: undefined }), false);
  assert.notEqual((await import('./stream-safe.js')).indicatorStatus({ ...snapshot, findings: [], listen: false, default_output_virtual: true }), 'clear');
});

test('clear mock leaves only the unverified Listen check', async () => {
  const { mockSnapshot } = await import('./stream-safe-mock.js');
  const snapshot = mockSnapshot('clear');
  assert.equal(snapshot.cable_mode, 'exclusive');
  assert.equal(snapshot.default_output_virtual, false);
  assert.equal(snapshot.communications_virtual, false);
  assert.equal(snapshot.sessions_complete, true);
  assert.deepEqual(snapshot.findings.map(f => f.code), ['stream_safe.listen_unknown']);
  assert.equal(snapshot.findings[0].severity, 'info');
});

test('clear mock includes system sounds for grouping', async () => {
  const { mockSnapshot } = await import('./stream-safe-mock.js');
  const systems = mockSnapshot('clear').sessions.filter(session => session.pid === 0);
  assert.equal(systems.length, 2);
  assert.equal(systems[0].endpoint_id, systems[1].endpoint_id);
});

test('mock monitoring findings are informational', async () => {
  const { mockSnapshot } = await import('./stream-safe-mock.js');
  const monitors = mockSnapshot('all').findings.filter(f => f.code === 'stream_safe.voice_monitor' || f.code === 'stream_safe.soundboard_monitor');
  assert.equal(monitors.length, 2);
  assert.ok(monitors.every(f => f.severity === 'info'));
});

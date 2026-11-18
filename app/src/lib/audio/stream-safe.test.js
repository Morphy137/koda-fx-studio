// @ts-nocheck
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { createStreamSafeController, fixMonitor, indicatorStatus } from './stream-safe.js';
import { mockSnapshot, setMockRoute } from './stream-safe-mock.js';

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

test('the problems mock reports Listen enabled with the device named', () => {
  const listen = mockSnapshot('problems').findings.find(f => f.code === 'stream_safe.listen_enabled');
  assert.equal(listen.action, 'disable_listen');
  assert.ok(listen.detail.includes('USB Microphone'));
  assert.equal(mockSnapshot('problems').findings.some(f => f.code === 'stream_safe.listen_unknown'), false);
});

test('stream mode removes the monitoring findings from the mock', () => {
  const monitors = mode => mockSnapshot('problems', mode).findings.filter(f => f.code.endsWith('_monitor'));
  assert.equal(monitors(false).length, 2);
  assert.ok(monitors(false).every(f => f.severity === 'info'));
  assert.equal(monitors(true).length, 0);
});

const appByName = (snapshot, name) => snapshot.sessions.find(s => s.display_name === name);

test('mock routing is supported by default and system sounds are never routable', () => {
  const snapshot = mockSnapshot('clear');
  assert.equal(snapshot.routing.status, 'supported');
  assert.deepEqual(snapshot.routing.targets.map(t => t.is_virtual), [false, false, true]);
  assert.equal(snapshot.routing.stream_mix.available, false);
  assert.equal(snapshot.routing.stream_mix.second_cable, null);
  for (const session of snapshot.sessions) {
    assert.equal(session.route.routable, !session.system_sounds);
    if (session.system_sounds) assert.equal(session.route.not_routable, 'system_sounds');
  }
  assert.equal(new Set(snapshot.sessions.filter(s => s.pid !== 0).map(s => s.pid)).size, 3, 'app pids are unique');
  assert.ok(snapshot.devices.some(d => d.id === snapshot.default_output_id));
});

test('an override moves the session to the routed output and a virtual one raises the finding', () => {
  const chrome = appByName(mockSnapshot('clear'), 'Google Chrome');
  const toSpeakers = appByName(mockSnapshot('clear', false, 0, true, true, { overrides: { [chrome.pid]: 'mock-speakers' } }), 'Google Chrome');
  assert.equal(toSpeakers.endpoint_id, 'mock-speakers');
  assert.equal(toSpeakers.route.override_id, 'mock-speakers');
  assert.equal(toSpeakers.route.override_name, toSpeakers.endpoint_name);
  assert.equal(mockSnapshot('clear', false, 0, true, true, { overrides: { [chrome.pid]: 'mock-speakers' } }).findings.some(f => f.code === 'stream_safe.app_routed_virtual'), false);

  const snapshot = mockSnapshot('clear', false, 0, true, true, { overrides: { [chrome.pid]: 'mock-cable' } });
  const finding = snapshot.findings.find(f => f.code === 'stream_safe.app_routed_virtual');
  assert.equal(finding.severity, 'warning');
  assert.equal(finding.action, 'none');
  assert.equal(finding.detail, 'Google Chrome');
  assert.equal(appByName(snapshot, 'Google Chrome').route.override_id, 'mock-cable');
});

test('setting, clearing and rejecting mock routes mirrors the backend', () => {
  const chrome = appByName(mockSnapshot('clear'), 'Google Chrome').pid;
  const set = setMockRoute({}, chrome, 'mock-headphones');
  assert.deepEqual(set, { [chrome]: 'mock-headphones' });
  assert.deepEqual(setMockRoute(set, chrome, null), {});
  assert.deepEqual(setMockRoute({}, chrome, null), {});
  const code = expected => error => error.code === expected;
  assert.throws(() => setMockRoute({}, 0, 'mock-speakers'), code('audio.route_not_routable'));
  assert.throws(() => setMockRoute({}, chrome, 'nowhere'), code('audio.route_unknown_device'));
  assert.throws(() => setMockRoute({}, chrome, 'mock-speakers', 'unsupported'), code('audio.route_unsupported'));
  assert.throws(() => setMockRoute({}, chrome, null, 'pending'), code('audio.route_unsupported'));
});

test('mock routing unsupported or pending offers no routes and ignores stored overrides', () => {
  const chrome = appByName(mockSnapshot('clear'), 'Google Chrome').pid;
  const overrides = { [chrome]: 'mock-cable' };
  const unsupported = mockSnapshot('clear', false, 0, true, true, { status: 'unsupported', overrides });
  assert.equal(unsupported.routing.status, 'unsupported');
  assert.ok(unsupported.routing.reason);
  assert.deepEqual(unsupported.routing.targets, []);
  assert.equal(appByName(unsupported, 'Google Chrome').route.not_routable, 'unsupported');
  assert.equal(appByName(unsupported, 'Google Chrome').route.override_id, null);
  assert.equal(unsupported.findings.some(f => f.code === 'stream_safe.app_routed_virtual'), false);
  const pending = mockSnapshot('clear', false, 0, true, true, { status: 'pending' });
  assert.equal(pending.routing.reason, null);
  assert.equal(appByName(pending, 'Google Chrome').route.not_routable, 'pending');
});

test('the mock second cable only changes the Stream mix block', () => {
  const snapshot = mockSnapshot('clear', false, 0, true, true, { secondCable: true });
  assert.ok(snapshot.routing.stream_mix.second_cable);
  assert.equal(snapshot.routing.stream_mix.available, false);
});

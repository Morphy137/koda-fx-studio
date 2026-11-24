// @ts-nocheck
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { collectIssues, worstSeverity } from './issues.js';

const finding = (code, severity, action = 'inspect_output', detail = null) => ({ code: `stream_safe.${code}`, severity, action, detail });

test('everything fine reports nothing', () => {
  assert.deepEqual(collectIssues({ engineState: 'running', findings: [finding('x', 'info', 'none')] }), []);
});

test('engine states other than running are issues; failed is danger', () => {
  assert.equal(collectIssues({ engineState: 'stopped' })[0].severity, 'warn');
  assert.equal(collectIssues({ engineState: 'reconnecting' })[0].severity, 'warn');
  assert.equal(collectIssues({ engineState: 'starting' })[0].severity, 'warn');
  const [failed] = collectIssues({ engineState: 'failed' });
  assert.equal(failed.severity, 'danger');
  assert.equal(failed.href, '/device');
  assert.equal(collectIssues({ engineState: 'something_new' })[0].titleKey, 'titlebar.issues.engine_unknown');
});

test('a crashed engine being rebuilt is a danger issue, whatever the state', () => {
  const [issue] = collectIssues({ engineState: null, engineRecovering: true });
  assert.equal(issue.id, 'engine');
  assert.equal(issue.severity, 'danger');
  assert.equal(issue.titleKey, 'titlebar.issues.engine_recovering');
  assert.equal(issue.href, '/device');
});

test('engine is silent until its first snapshot', () => {
  assert.deepEqual(collectIssues({ engineLoaded: false, engineState: null }), []);
});

test('notes and info findings are not issues; warnings and problems are', () => {
  const issues = collectIssues({
    engineState: 'running',
    findings: [finding('listen', 'info', 'inspect_listen'), finding('monitor', 'info', 'disable_voice_monitor'), finding('a', 'warning'), finding('b', 'problem', 'use_physical_output')],
  });
  assert.deepEqual(issues.map((i) => i.id), ['stream_safe:stream_safe.b', 'stream_safe:stream_safe.a']);
});

test('findings link to the screen where they are fixed', () => {
  const hrefOf = (action) => collectIssues({ engineState: 'running', findings: [finding('f', 'warning', action)] })[0].href;
  assert.equal(hrefOf('retry_exclusive'), '/device');
  assert.equal(hrefOf('disable_voice_monitor'), '/voice');
  assert.equal(hrefOf('disable_soundboard_monitor'), '/soundboard');
  assert.equal(hrefOf('use_physical_output'), '/mixer');
  assert.equal(hrefOf('disable_listen'), '/mixer');
});

test('finding keys and detail feed the translation', () => {
  const [issue] = collectIssues({ engineState: 'running', findings: [finding('cable_shared', 'problem', 'retry_exclusive', 'why')] });
  assert.equal(issue.titleKey, 'stream_safe.finding.cable_shared.title');
  assert.equal(issue.reasonKey, 'stream_safe.finding.cable_shared.body');
  assert.deepEqual(issue.params, { detail: 'why' });
});

test('soundboard load failure links to the soundboard; ordering is danger first and stable', () => {
  const issues = collectIssues({ engineState: 'stopped', findings: [finding('a', 'warning')], soundboardError: 'disk' });
  assert.deepEqual(issues.map((i) => i.id), ['soundboard_load', 'engine', 'stream_safe:stream_safe.a']);
  assert.equal(issues[0].href, '/soundboard');
  assert.equal(issues[0].detail, 'disk');
});

test('worst severity', () => {
  assert.equal(worstSeverity([]), null);
  assert.equal(worstSeverity(collectIssues({ engineState: 'stopped' })), 'warn');
  assert.equal(worstSeverity(collectIssues({ engineState: 'stopped', soundboardError: 'x' })), 'danger');
});

test('a live feedback detection is a danger with one-click fixes, ahead of warnings', () => {
  const issues = collectIssues({
    engineState: 'stopped',
    feedback: { risk: 'speakers', detected: true, ducked: true },
  });
  assert.deepEqual(issues.map((i) => i.id), ['feedback_live', 'engine', 'feedback_risk']);
  const [live] = issues;
  assert.equal(live.severity, 'danger');
  assert.equal(live.reasonKey, 'feedback.live.body_ducked');
  assert.equal(live.href, '/');
  assert.deepEqual(live.fixes.map((f) => f.id), ['monitor_off', 'monitor_lower']);
});

test('feedback that was not ducked says so', () => {
  const [live] = collectIssues({ engineState: 'running', feedback: { detected: true, ducked: false } });
  assert.equal(live.reasonKey, 'feedback.live.body');
});

test('a risky output is a warning that names the reason', () => {
  const [risk] = collectIssues({ engineState: 'running', feedback: { risk: 'mic_device' } });
  assert.equal(risk.id, 'feedback_risk');
  assert.equal(risk.severity, 'warn');
  assert.equal(risk.reasonKey, 'feedback.risk.mic_device');
  assert.equal(collectIssues({ engineState: 'running', feedback: { risk: 'new_kind' } })[0].reasonKey, 'feedback.risk.unknown');
});

test('no feedback state reports nothing', () => {
  assert.deepEqual(collectIssues({ engineState: 'running', feedback: { risk: null, detected: false } }), []);
  assert.deepEqual(collectIssues({ engineState: 'running', feedback: null }), []);
});

test('a pending VB-Cable restart is a warning with a restart action', () => {
  const issues = collectIssues({ engineState: 'running', setup: { cable: 'reboot_pending' } });
  assert.equal(issues.length, 1);
  assert.equal(issues[0].id, 'setup_reboot');
  assert.equal(issues[0].run, 'open_setup');
  assert.deepEqual(issues[0].fixes.map((fix) => fix.id), ['restart_now']);
  assert.equal(worstSeverity(issues), 'warn');
});

test('a skipped VB-Cable is a gentle, dismissible reminder', () => {
  const issues = collectIssues({ engineState: 'running', setup: { cable: 'skipped' } });
  assert.deepEqual(issues.map((issue) => [issue.id, issue.severity]), [['setup_cable_skipped', 'info']]);
  assert.equal(issues[0].fixes[0].id, 'dismiss_cable_reminder');
  assert.equal(worstSeverity(issues), 'info');
  assert.deepEqual(collectIssues({ engineState: 'running', setup: { cable: 'skipped', reminderDismissed: true } }), []);
});

test('an unfinished setup is a reminder ranked after real problems', () => {
  const issues = collectIssues({ engineState: 'stopped', setup: { cable: 'present', unfinished: true } });
  assert.deepEqual(issues.map((issue) => issue.id), ['engine', 'setup_unfinished']);
  assert.equal(worstSeverity(issues), 'warn');
  assert.deepEqual(collectIssues({ engineState: 'running', setup: { cable: 'present' } }), []);
});

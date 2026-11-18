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

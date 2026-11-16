// @ts-nocheck
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
const source = readFileSync(new URL('./MixerScreen.svelte', import.meta.url), 'utf8');
test('title bar indicator uses the existing pill visual language without a border', () => {
  const titlebar = readFileSync(new URL('../../shell/TitleBar.svelte', import.meta.url), 'utf8');
  assert.match(titlebar, /--titlebar-pill-height/);
  assert.doesNotMatch(titlebar, /border:\s*1px solid currentColor/);
});

test('session cards show output and expose a communications switch outside the card button', () => {
  assert.match(source, /class="session-device"/);
  assert.match(source, /class="session-control"[\s\S]*?<Toggle/);
});

test('mixer exposes accessible help, mode switch and grouped findings', () => {
  assert.match(source, /<IconButton[\s\S]*?icon="info"/);
  assert.match(source, /<Toggle[\s\S]*?stream_mode_active/);
  assert.match(source, /groupFindings\(/);
  assert.doesNotMatch(source, /Math\.round\(session\.level \* 100\)/);
  assert.doesNotMatch(source, /<div class="card-toggle"/);
});

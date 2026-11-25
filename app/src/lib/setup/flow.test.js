// @ts-nocheck
import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  autoStart, componentsScreen, initialInstall, installReducer, nextQuickStep, nextStage,
  noiseFloor, noiseSuggestion, passesStraightThrough, prevQuickStep, fileName, canSkipRestart,
} from './flow.js';

const state = (patch = {}) => ({
  stage: 'components', quick_step: 'mic', completed: false, tour_done: false, cable: 'unknown',
  reboot_boot_unix: null, reminder_dismissed: false, last_attempt: null, noise_floor_db: null, ...patch,
});
const components = (patch = {}) => ({
  cable: 'ready', cable_input: true, cable_output: true, driver_installed: true, microphones: 1, k688: false, outputs: 1, ...patch,
});
const status = (s = {}, c = {}, stale = false) => ({ state: state(s), components: components(c), reboot_did_not_help: stale });

test('everything present passes straight through', () => {
  assert.equal(componentsScreen(status({ cable: 'present' })), 'ready');
  assert.equal(passesStraightThrough(status({ cable: 'present' })), true);
  assert.equal(componentsScreen(null), 'checking');
});

test('a missing cable blocks first, then a missing microphone', () => {
  assert.equal(componentsScreen(status({ cable: 'missing' }, { cable: 'missing', microphones: 0 })), 'cable_missing');
  assert.equal(componentsScreen(status({ cable: 'present' }, { microphones: 0 })), 'no_mic');
  assert.equal(passesStraightThrough(status({}, { microphones: 0 })), false);
});

test('a pending restart, and a restart that did not help', () => {
  assert.equal(componentsScreen(status({ cable: 'reboot_pending' }, { cable: 'needs_reboot' })), 'cable_reboot');
  assert.equal(componentsScreen(status({ cable: 'reboot_pending' }, { cable: 'needs_reboot' }, true)), 'cable_stale');
});

test('a restart pending after a fresh install shows even with the endpoints listed', () => {
  const listed = status({ cable: 'reboot_pending' }, { cable: 'ready' });
  assert.equal(componentsScreen(listed), 'cable_reboot');
  assert.equal(passesStraightThrough(listed), false);
  assert.equal(canSkipRestart(listed), true);
  // Endpoints not there yet: the user cannot go on without the restart.
  assert.equal(canSkipRestart(status({ cable: 'reboot_pending' }, { cable: 'needs_reboot' })), false);
  assert.equal(canSkipRestart(status({ cable: 'present' })), false);
  assert.equal(canSkipRestart(null), false);
});

test('a skipped cable lets the user through without passing silently', () => {
  const skipped = status({ cable: 'skipped' }, { cable: 'missing' });
  assert.equal(componentsScreen(skipped), 'ready');
  assert.equal(passesStraightThrough(skipped), false);
  assert.equal(componentsScreen(status({ cable: 'skipped' }, { cable: 'needs_reboot' })), 'ready');
});

test('no monitoring output does not pass silently but does not block', () => {
  const noOutput = status({ cable: 'present' }, { outputs: 0 });
  assert.equal(componentsScreen(noOutput), 'ready');
  assert.equal(passesStraightThrough(noOutput), false);
});

test('stages and quick steps advance and stop at the ends', () => {
  assert.equal(nextStage('components'), 'quick_setup');
  assert.equal(nextStage('quick_setup'), 'tour');
  assert.equal(nextStage('tour'), 'done');
  assert.equal(nextStage('done'), 'done');
  assert.equal(nextQuickStep('mic'), 'noise');
  assert.equal(nextQuickStep('preset'), 'apps');
  assert.equal(nextQuickStep('apps'), null);
  assert.equal(prevQuickStep('noise'), 'mic');
  assert.equal(prevQuickStep('mic'), null);
});

test('the flow waits for a visible window and respects "later"', () => {
  assert.equal(autoStart(state(), { visible: true, postponed: false }), 'wizard');
  assert.equal(autoStart(state({ stage: 'quick_setup' }), { visible: true, postponed: false }), 'wizard');
  // Launched at sign-in: hidden, nothing pops up until the window is shown.
  assert.equal(autoStart(state(), { visible: false, postponed: false }), null);
  assert.equal(autoStart(state(), { visible: true, postponed: true }), null);
  assert.equal(autoStart(state({ stage: 'tour' }), { visible: true, postponed: false }), 'tour');
  assert.equal(autoStart(state({ stage: 'tour', tour_done: true }), { visible: true, postponed: false }), null);
  assert.equal(autoStart(state({ stage: 'done' }), { visible: true, postponed: false }), null);
  assert.equal(autoStart(null, { visible: true, postponed: false }), null);
});

const PACK = { path: 'C:/Users/me/Downloads/VBCABLE_Driver_Pack45.zip', modified_unix: 1, size: 10 };

test('guided install: download, found, install, success', () => {
  let s = initialInstall();
  s = installReducer(s, { type: 'start' });
  assert.equal(s.phase, 'intro', 'nothing to install yet');
  s = installReducer(s, { type: 'open_page' });
  assert.equal(s.phase, 'waiting');
  s = installReducer(s, { type: 'pack_found', pack: PACK });
  assert.equal(s.phase, 'found');
  s = installReducer(s, { type: 'start' });
  assert.equal(s.phase, 'installing');
  // Polling while the installer runs changes nothing.
  assert.equal(installReducer(s, { type: 'pack_found', pack: PACK }), s);
  assert.equal(installReducer(s, { type: 'picked', path: 'x' }), s);
  assert.equal(installReducer(s, { type: 'result', result: 'installed' }).phase, 'installed');
});

test('guided install: restart needed, declined, cancelled, errors', () => {
  const installing = { phase: 'installing', pack: PACK, notice: null };
  assert.equal(installReducer(installing, { type: 'result', result: 'reboot_needed' }).phase, 'reboot');
  const declined = installReducer(installing, { type: 'result', result: 'declined' });
  assert.deepEqual([declined.phase, declined.notice], ['found', 'attempt_declined']);
  const cancelled = installReducer(installing, { type: 'result', result: 'not_installed' });
  assert.equal(cancelled.notice, 'attempt_not_installed');
  const untrusted = installReducer(installing, { type: 'error', code: 'setup.untrusted_installer' });
  assert.deepEqual([untrusted.phase, untrusted.notice], ['found', 'setup.untrusted_installer']);
  const noPack = installReducer({ phase: 'waiting', pack: null, notice: null }, { type: 'error', code: 'setup.pack_not_found' });
  assert.equal(noPack.phase, 'waiting');
  // A retry clears the notice.
  assert.equal(installReducer(declined, { type: 'start' }).notice, null);
});

test('a picked file wins over the Downloads polling; a previous attempt is announced', () => {
  let s = installReducer(initialInstall(), { type: 'picked', path: 'D:/pack/VBCABLE_Setup_x64.exe' });
  assert.equal(s.phase, 'found');
  s = installReducer(s, { type: 'pack_found', pack: PACK });
  assert.equal(s.pack.path, 'D:/pack/VBCABLE_Setup_x64.exe');
  assert.equal(initialInstall('interrupted').notice, 'attempt_interrupted');
  assert.equal(installReducer(s, { type: 'back' }).phase, 'intro');
  assert.equal(fileName(PACK.path), 'VBCABLE_Driver_Pack45.zip');
  assert.equal(fileName('C:\\x\\y.zip'), 'y.zip');
});

test('the noise floor ignores short loud moments', () => {
  const levels = [-70, -69, -71, -68, -20, -70, -72, -15, -69, -70];
  assert.ok(noiseFloor(levels) <= -69);
  assert.equal(noiseFloor([]), null);
  assert.equal(noiseFloor([-Infinity, NaN]), null);
});

test('room suggestions scale the denoiser and set a gate threshold', () => {
  assert.equal(noiseSuggestion(null), null);
  const quiet = noiseSuggestion(-72);
  assert.equal(quiet.level, 'quiet');
  assert.equal(quiet.params['gate.threshold_db'], -64);
  assert.equal(quiet.params['denoise.attenuation_limit_db'], 30);
  assert.equal(noiseSuggestion(-50).level, 'moderate');
  const noisy = noiseSuggestion(-30);
  assert.equal(noisy.level, 'noisy');
  assert.equal(noisy.params['denoise.attenuation_limit_db'], 100);
  assert.equal(noisy.params['gate.threshold_db'], -22);
  assert.equal(noiseSuggestion(-72, -61.5).params['gate.threshold_db'], -61.5);
  assert.equal(noiseSuggestion(-120).params['gate.threshold_db'], -80);
});

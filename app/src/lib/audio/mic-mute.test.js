// @ts-nocheck
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { createReleaseHold, isSilenced, micMuteState } from './mic-mute.js';

function fakeTimers() {
  let next = 1;
  const tasks = new Map();
  return {
    setTimeout: (fn) => { tasks.set(next, fn); return next++; },
    clearTimeout: (id) => { tasks.delete(id); },
    fire: () => { const all = [...tasks.values()]; tasks.clear(); all.forEach((fn) => fn()); },
    pending: () => tasks.size,
  };
}

test('the two mutes fold into one state', () => {
  assert.equal(micMuteState(false, false), 'live');
  assert.equal(micMuteState(true, false), 'app');
  assert.equal(micMuteState(false, true), 'device');
  assert.equal(micMuteState(true, true), 'both');
  assert.equal(isSilenced('live'), false);
  assert.equal(isSilenced('device'), true);
});

test('the device mute shows at once and hides only after the hold', () => {
  const timers = fakeTimers();
  const seen = [];
  const hold = createReleaseHold((v) => seen.push(v), 400, timers);
  hold.push(false);
  assert.deepEqual(seen, []);
  hold.push(true);
  assert.deepEqual(seen, [true]);
  hold.push(false);
  assert.deepEqual(seen, [true], 'still shown during the hold');
  timers.fire();
  assert.deepEqual(seen, [true, false]);
});

test('a flicker inside the hold never changes what is shown', () => {
  const timers = fakeTimers();
  const seen = [];
  const hold = createReleaseHold((v) => seen.push(v), 400, timers);
  hold.push(true);
  hold.push(false);
  hold.push(true);
  assert.equal(timers.pending(), 0, 'the release was cancelled');
  hold.push(false);
  hold.push(false);
  assert.equal(timers.pending(), 1, 'one release timer at a time');
  timers.fire();
  assert.deepEqual(seen, [true, false]);
});

// @ts-nocheck
import { test } from 'node:test';
import assert from 'node:assert/strict';
import * as info from './device-info.ts';

test('formats the USB id and the sample rate', () => {
  assert.equal(info.usbId({ vendor_id: '3142', product_id: '0068' }), '3142:0068');
  assert.equal(info.usbId({ vendor_id: '3142', product_id: null }), null);
  assert.equal(info.formatSampleRate(48000), '48');
  assert.equal(info.formatSampleRate(44100), '44.1');
});

test('controls test passes signal and level, and never undoes a check', () => {
  let p = info.initialProgress();
  p = info.advanceProgress(p, { peakDb: -70, hardwareMuted: false }, false);
  assert.deepEqual(p, info.initialProgress());
  p = info.advanceProgress(p, { peakDb: -40, hardwareMuted: false }, false);
  assert.equal(p.signal, true);
  assert.equal(p.level, false);
  assert.equal(info.isComplete(p, false), false);
  p = info.advanceProgress(p, { peakDb: -18, hardwareMuted: false }, false);
  assert.equal(p.level, true);
  p = info.advanceProgress(p, { peakDb: -80, hardwareMuted: false }, false);
  assert.equal(p.signal && p.level, true);
  assert.equal(info.isComplete(p, false), true);
});

test('touch-mute needs a mute and then an unmute, only for models that report it', () => {
  let p = { signal: true, level: true, touchMute: 'idle' };
  assert.equal(info.advanceProgress(p, { peakDb: -90, hardwareMuted: true }, false).touchMute, 'idle');
  p = info.advanceProgress(p, { peakDb: -90, hardwareMuted: true }, true);
  assert.equal(p.touchMute, 'muted');
  assert.equal(info.isComplete(p, true), false);
  p = info.advanceProgress(p, { peakDb: -30, hardwareMuted: false }, true);
  assert.equal(p.touchMute, 'done');
  assert.equal(info.isComplete(p, true), true);
});

test('a muted device does not count as signal', () => {
  const p = info.advanceProgress(info.initialProgress(), { peakDb: -18, hardwareMuted: true }, true);
  assert.equal(p.signal, false);
  assert.equal(p.level, false);
});

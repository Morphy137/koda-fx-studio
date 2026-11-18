// @ts-nocheck
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { loweredMonitorDb, monitorDevice, monitorOutputRisk } from './feedback.js';

const render = (id, over = {}) => ({ id, flow: 'render', kind: 'other', is_default: false, output_risk: null, ...over });
const devices = [
  render('cable', { kind: 'virtual_cable', is_default: true }),
  render('phones', { is_default: true }),
  render('speakers', { output_risk: 'speakers' }),
  render('jack', { output_risk: 'mic_device' }),
  { id: 'mic', flow: 'capture', kind: 'microphone', is_default: true },
];

test('no risk while monitoring is off', () => {
  assert.equal(monitorOutputRisk({ devices, monitorDeviceId: 'speakers', monitoring: false }), null);
});

test('a risky saved device is reported while monitoring', () => {
  assert.equal(monitorOutputRisk({ devices, monitorDeviceId: 'speakers', monitoring: true }), 'speakers');
  assert.equal(monitorOutputRisk({ devices, monitorDeviceId: 'jack', monitoring: true }), 'mic_device');
});

test('the open stream wins over the saved choice', () => {
  assert.equal(monitorOutputRisk({ devices, activeMonitorId: 'phones', monitorDeviceId: 'speakers', monitoring: true }), null);
});

test('automatic choice uses the default render device and skips the cable', () => {
  assert.equal(monitorDevice(devices, null, null).id, 'phones');
  const risky = devices.map((d) => (d.id === 'phones' ? { ...d, output_risk: 'unknown' } : d));
  assert.equal(monitorOutputRisk({ devices: risky, monitoring: true }), 'unknown');
});

test('an unknown device id is no risk', () => {
  assert.equal(monitorOutputRisk({ devices, monitorDeviceId: 'gone', monitoring: true }), null);
});

test('lowering the monitor stops at the minimum', () => {
  assert.equal(loweredMonitorDb(0), -12);
  assert.equal(loweredMonitorDb(-55), -60);
});

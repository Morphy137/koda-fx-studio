// @ts-nocheck
import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  DEFAULT_ROUTE_VALUE,
  cardRouteState,
  defaultOutputName,
  endpointFromValue,
  routeOptions,
  routeValue,
  routingStatus,
  streamMixState,
} from './routing.js';
import { groupFindings } from './findings.js';

const HEADPHONES = { id: 'hp', name: 'Headphones', is_virtual: false };
const CABLE = { id: 'cable', name: 'CABLE Input', is_virtual: true };
const LABELS = { defaultLabel: 'Windows default (Headphones)', virtualName: name => `${name} (virtual)`, virtualDescription: 'Into your mic' };
const route = (patch = {}) => ({ routable: true, override_id: null, override_name: null, not_routable: null, ...patch });

test('the picker lists the Windows default first, then every target with virtual ones flagged', () => {
  const options = routeOptions([HEADPHONES, CABLE], route(), LABELS);
  assert.deepEqual(options.map(option => option.value), [DEFAULT_ROUTE_VALUE, 'hp', 'cable']);
  assert.equal(options[0].label, 'Windows default (Headphones)');
  assert.equal(options[1].label, 'Headphones');
  assert.equal(options[2].label, 'CABLE Input (virtual)');
  assert.equal(options[2].description, 'Into your mic');
  assert.equal(options[2].icon, 'warning');
  assert.equal(options[1].description, undefined);
});

test('an override that is not a target stays selectable so the card shows the real output', () => {
  const options = routeOptions([HEADPHONES], route({ override_id: 'usb', override_name: 'USB DAC' }), LABELS);
  assert.deepEqual(options.map(option => option.value), [DEFAULT_ROUTE_VALUE, 'hp', 'usb']);
  assert.equal(options.at(-1).label, 'USB DAC');
  assert.equal(routeOptions([], route({ override_id: 'usb' }), LABELS).at(-1).label, 'usb');
});

test('picker values map to the endpoint the backend expects', () => {
  assert.equal(routeValue(route()), DEFAULT_ROUTE_VALUE);
  assert.equal(routeValue(undefined), DEFAULT_ROUTE_VALUE);
  assert.equal(routeValue(route({ override_id: 'hp' })), 'hp');
  assert.equal(endpointFromValue(DEFAULT_ROUTE_VALUE), null);
  assert.equal(endpointFromValue('hp'), 'hp');
});

test('an app Windows can route gets a picker, marked when it has its own output', () => {
  const routing = { targets: [HEADPHONES, CABLE] };
  assert.deepEqual(cardRouteState({ route: route() }, routing), { kind: 'picker', overridden: false, virtual: false, reason: null });
  assert.deepEqual(cardRouteState({ route: route({ override_id: 'hp' }) }, routing), { kind: 'picker', overridden: true, virtual: false, reason: null });
  assert.equal(cardRouteState({ route: route({ override_id: 'cable' }) }, routing).virtual, true);
});

test('a virtual override is recognised from the device list when it is not a target', () => {
  const devices = [{ id: 'cable-b', kind: 'virtual_cable' }, { id: 'usb', kind: 'other' }];
  assert.equal(cardRouteState({ route: route({ override_id: 'cable-b' }) }, { targets: [] }, devices).virtual, true);
  assert.equal(cardRouteState({ route: route({ override_id: 'usb' }) }, { targets: [] }, devices).virtual, false);
});

test('system sounds, own app and an unsupported Windows show nothing; no audio context explains itself', () => {
  const none = { kind: 'none', overridden: false, virtual: false, reason: null };
  assert.deepEqual(cardRouteState({ system: true, route: route({ routable: false, not_routable: 'system_sounds' }) }, { targets: [] }), none);
  assert.deepEqual(cardRouteState({ route: route({ routable: false, not_routable: 'own_app' }) }, { targets: [] }), none);
  assert.deepEqual(cardRouteState({ route: route({ routable: false, not_routable: 'unsupported' }) }, { targets: [] }), none);
  assert.deepEqual(cardRouteState({ route: route({ routable: false, not_routable: 'pending' }) }, { targets: [] }), none);
  assert.deepEqual(cardRouteState({}, null), none);
  const reason = cardRouteState({ route: route({ routable: false, not_routable: 'no_audio_context' }) }, { targets: [] });
  assert.equal(reason.kind, 'reason');
  assert.equal(reason.reason, 'no_audio_context');
});

test('routing status falls back to unknown without a routing block', () => {
  assert.equal(routingStatus(null), 'unknown');
  assert.equal(routingStatus({}), 'unknown');
  assert.equal(routingStatus({ routing: { status: 'bogus' } }), 'unknown');
  for (const status of ['supported', 'unsupported', 'pending']) assert.equal(routingStatus({ routing: { status } }), status);
});

test('the default output is named from the device list', () => {
  const snapshot = { default_output_id: 'hp', devices: [{ id: 'sp', name: 'Speakers' }, { id: 'hp', name: 'Headphones' }] };
  assert.equal(defaultOutputName(snapshot), 'Headphones');
  assert.equal(defaultOutputName({ ...snapshot, default_output_id: 'gone' }), null);
  assert.equal(defaultOutputName({ devices: [] }), null);
  assert.equal(defaultOutputName(null), null);
});

test('stream mix reports the second cable but is never available', () => {
  assert.deepEqual(streamMixState({ stream_mix: { second_cable: null, available: false } }), { cable: null });
  assert.deepEqual(streamMixState({ stream_mix: { second_cable: 'CABLE-B', available: true } }), { cable: 'CABLE-B' });
  assert.deepEqual(streamMixState(undefined), { cable: null });
});

test('the app_routed_virtual finding is a warning row with no destination', () => {
  const groups = groupFindings([{ code: 'stream_safe.app_routed_virtual', severity: 'warning', action: 'none', detail: 'Chrome' }]);
  assert.equal(groups.length, 1);
  assert.equal(groups[0].destination, 'none');
  assert.equal(groups[0].findings[0].detail, 'Chrome');
});

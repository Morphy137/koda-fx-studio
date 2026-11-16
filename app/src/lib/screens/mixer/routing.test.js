// @ts-nocheck
import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  cardRouteState,
  defaultOutputName,
  hasRouteOverride,
  routeChoices,
  routingStatus,
  streamMixState,
} from './routing.js';
import { groupFindings } from './findings.js';

const HEADPHONES = { id: 'hp', name: 'Headphones', is_virtual: false };
const CABLE = { id: 'cable', name: 'CABLE Input', is_virtual: true };
const LABELS = { defaultLabel: 'Windows default (Headphones)' };
const route = (patch = {}) => ({ routable: true, override_id: null, override_name: null, not_routable: null, ...patch });

test('the menu lists the Windows default first, then every target with virtual ones flagged', () => {
  const choices = routeChoices([HEADPHONES, CABLE], route(), LABELS);
  assert.deepEqual(choices.map(choice => choice.endpointId), [null, 'hp', 'cable']);
  assert.deepEqual(choices.map(choice => choice.label), ['Windows default (Headphones)', 'Headphones', 'CABLE Input']);
  assert.deepEqual(choices.map(choice => choice.virtual), [false, false, true]);
  assert.equal(new Set(choices.map(choice => choice.id)).size, choices.length);
});

test('exactly the current route is checked', () => {
  const checked = (patch) => routeChoices([HEADPHONES, CABLE], route(patch), LABELS).map(choice => choice.checked);
  assert.deepEqual(checked(), [true, false, false]);
  assert.deepEqual(checked({ override_id: 'hp' }), [false, true, false]);
  assert.deepEqual(checked({ override_id: 'cable' }), [false, false, true]);
  assert.deepEqual(routeChoices([HEADPHONES], undefined, LABELS).map(choice => choice.checked), [true, false]);
});

test('an override that is not a target stays listed so the menu shows the real output', () => {
  const choices = routeChoices([HEADPHONES], route({ override_id: 'usb', override_name: 'USB DAC' }), LABELS);
  assert.deepEqual(choices.map(choice => choice.endpointId), [null, 'hp', 'usb']);
  assert.equal(choices.at(-1).label, 'USB DAC');
  assert.equal(choices.at(-1).checked, true);
  assert.equal(routeChoices([], route({ override_id: 'usb' }), LABELS).at(-1).label, 'usb');
});

test('an own output is detected on any listed session', () => {
  assert.equal(hasRouteOverride([]), false);
  assert.equal(hasRouteOverride([{ route: route() }, {}]), false);
  assert.equal(hasRouteOverride([{ route: route() }, { route: route({ override_id: 'hp' }) }]), true);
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

test('own audio of the app is flagged', () => {
  const own = cardRouteState({ route: route({ routable: false, not_routable: 'own_app' }) }, { targets: [] });
  assert.deepEqual(own, { kind: 'own_app', overridden: false, virtual: false, reason: null });
});

test('system sounds and an unsupported Windows show nothing; no audio context explains itself', () => {
  const none = { kind: 'none', overridden: false, virtual: false, reason: null };
  assert.deepEqual(cardRouteState({ system: true, route: route({ routable: false, not_routable: 'system_sounds' }) }, { targets: [] }), none);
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

test('stream mix reports only the second cable', () => {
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

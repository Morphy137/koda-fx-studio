// Presentation logic of per-app output routing: what a session card offers (a "Play on" menu, the
// app's own-card note, a short reason, nothing), the menu's choices and the second-cable note.
// Pure, so it is tested without the UI; every user-facing string is passed in by the caller.

/** @typedef {import('$lib/audio/stream-safe.svelte').StreamSafeSnapshot} Snapshot */
/** @typedef {import('$lib/audio/stream-safe.svelte').StreamSafeRouting} Routing */
/** @typedef {import('$lib/audio/stream-safe.svelte').StreamSafeRoute} Route */
/** @typedef {import('$lib/audio/stream-safe.svelte').RoutingTarget} Target */
/** @typedef {'supported' | 'unsupported' | 'pending' | 'unknown'} RoutingStatus */
/** @typedef {{kind: 'picker' | 'own_app' | 'reason' | 'none', overridden: boolean, virtual: boolean, reason: string | null}} CardRouteState */
/** @typedef {{id: string, label: string, endpointId: string | null, checked: boolean, virtual: boolean}} RouteChoice */

const REASON_SHOWN = 'no_audio_context';
const OWN_APP = 'own_app';

/** `unknown` when the snapshot carries no routing block (an older backend).
 * @param {{routing?: Routing | null} | null | undefined} snapshot @returns {RoutingStatus} */
export function routingStatus(snapshot) {
  const status = snapshot?.routing?.status;
  return status === 'supported' || status === 'unsupported' || status === 'pending' ? status : 'unknown';
}

/** Friendly name of the output Windows currently uses by default, when it is in the device list.
 * @param {{default_output_id?: string | null, devices?: {id: string, name: string}[]} | null | undefined} snapshot */
export function defaultOutputName(snapshot) {
  const id = snapshot?.default_output_id;
  if (!id) return null;
  return snapshot?.devices?.find(device => device.id === id)?.name ?? null;
}

/** Choices of the "Play on" menu: the Windows default first (`endpointId` null), then every target
 * with virtual ones flagged (the caller groups them under their own heading). An override pointing at an output that is not a target (changed in
 * Windows) is kept so the menu still shows where the app really plays. Exactly one is checked.
 * @param {Target[]} targets
 * @param {Route | null | undefined} route
 * @param {{defaultLabel: string}} labels
 * @returns {RouteChoice[]} */
export function routeChoices(targets, route, labels) {
  const overrideId = route?.override_id ?? null;
  /** @type {RouteChoice[]} */
  const choices = [{ id: 'windows-default', label: labels.defaultLabel, endpointId: null, checked: overrideId === null, virtual: false }];
  for (const target of targets) {
    choices.push({ id: `target:${target.id}`, label: target.name, endpointId: target.id, checked: target.id === overrideId, virtual: target.is_virtual });
  }
  if (overrideId && !targets.some(target => target.id === overrideId)) {
    choices.push({ id: `target:${overrideId}`, label: route?.override_name ?? overrideId, endpointId: overrideId, checked: true, virtual: false });
  }
  return choices;
}

/** True when at least one listed session plays on an output chosen for that app.
 * @param {{route?: Route | null}[]} sessions */
export function hasRouteOverride(sessions) {
  return sessions.some(session => session.route?.override_id != null);
}

/** True when the app's own output is a virtual cable, by the routing targets or the device list.
 * @param {Route} route @param {Target[]} targets @param {{id: string, kind?: string}[]} devices */
function overrideIsVirtual(route, targets, devices) {
  const id = route.override_id;
  if (!id) return false;
  const target = targets.find(item => item.id === id);
  if (target) return target.is_virtual;
  return devices.some(device => device.id === id && device.kind === 'virtual_cable');
}

/** What a session card offers. System sounds never get a "Play on" menu; the app's own audio is
 * flagged `own_app` so the card can say what it is; an app Windows cannot route gets a short reason
 * only when it is specific to the app (the section explains an unsupported Windows, so cards stay
 * quiet then).
 * @param {{system?: boolean, route?: Route | null}} session
 * @param {{targets?: Target[]} | null | undefined} routing
 * @param {{id: string, kind?: string}[]} [devices]
 * @returns {CardRouteState} */
export function cardRouteState(session, routing, devices = []) {
  const route = session.route;
  if (session.system || !route) return { kind: 'none', overridden: false, virtual: false, reason: null };
  const overridden = route.override_id != null;
  const virtual = overrideIsVirtual(route, routing?.targets ?? [], devices);
  if (route.routable) return { kind: 'picker', overridden, virtual, reason: null };
  if (route.not_routable === OWN_APP) return { kind: 'own_app', overridden: false, virtual: false, reason: null };
  if (route.not_routable === REASON_SHOWN) return { kind: 'reason', overridden, virtual, reason: REASON_SHOWN };
  return { kind: 'none', overridden, virtual, reason: null };
}

/** Stream mix is not implemented, so only the name of the second cable (null when not installed)
 * is reported, whatever the backend says about availability.
 * @param {Routing | null | undefined} routing
 * @returns {{cable: string | null}} */
export function streamMixState(routing) {
  return { cable: routing?.stream_mix?.second_cable ?? null };
}

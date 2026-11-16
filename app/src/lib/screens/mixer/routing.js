// Presentation logic of per-app output routing: what a session card offers (a device picker, a
// short reason, nothing), the picker's options and the Stream mix block. Pure, so it is tested
// without the UI; every user-facing string is passed in by the caller (i18n lives in the UI).

/** @typedef {import('$lib/audio/stream-safe.svelte').StreamSafeSnapshot} Snapshot */
/** @typedef {import('$lib/audio/stream-safe.svelte').StreamSafeRouting} Routing */
/** @typedef {import('$lib/audio/stream-safe.svelte').StreamSafeRoute} Route */
/** @typedef {import('$lib/audio/stream-safe.svelte').RoutingTarget} Target */
/** @typedef {'supported' | 'unsupported' | 'pending' | 'unknown'} RoutingStatus */
/** @typedef {{kind: 'picker' | 'reason' | 'none', overridden: boolean, virtual: boolean, reason: string | null}} CardRouteState */

/** Picker value of "follow the Windows default"; never a valid Windows endpoint id. */
export const DEFAULT_ROUTE_VALUE = '__windows_default__';

const REASON_SHOWN = 'no_audio_context';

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

/** @param {Route | null | undefined} route */
export function routeValue(route) {
  return route?.override_id ?? DEFAULT_ROUTE_VALUE;
}

/** The endpoint the backend expects: `null` means "back to the Windows default".
 * @param {string} value */
export function endpointFromValue(value) {
  return value === DEFAULT_ROUTE_VALUE ? null : value;
}

/** First option is always the Windows default, then every target; virtual targets are flagged.
 * An override pointing at an output that is not a target (changed in Windows) is kept so the
 * picker still shows where the app really plays.
 * @param {Target[]} targets
 * @param {Route | null | undefined} route
 * @param {{defaultLabel: string, virtualName: (name: string) => string, virtualDescription: string}} labels
 * @returns {import('$lib/ui').SelectOption[]} */
export function routeOptions(targets, route, labels) {
  /** @type {import('$lib/ui').SelectOption[]} */
  const options = [{ value: DEFAULT_ROUTE_VALUE, label: labels.defaultLabel }];
  for (const target of targets) {
    options.push(
      target.is_virtual
        ? { value: target.id, label: labels.virtualName(target.name), icon: 'warning', description: labels.virtualDescription }
        : { value: target.id, label: target.name },
    );
  }
  const overrideId = route?.override_id;
  if (overrideId && !targets.some(target => target.id === overrideId)) {
    options.push({ value: overrideId, label: route.override_name ?? overrideId });
  }
  return options;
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

/** What a session card shows below the tile. System sounds and the app's own audio never get a
 * picker; an app Windows cannot route gets a short reason only when it is specific to the app
 * (the section explains an unsupported Windows, so cards stay quiet then).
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
  if (route.not_routable === REASON_SHOWN) return { kind: 'reason', overridden, virtual, reason: REASON_SHOWN };
  return { kind: 'none', overridden, virtual, reason: null };
}

/** The Stream mix block is not implemented, so its control stays disabled whatever the backend
 * reports; only the name of the second cable (null when not installed) varies.
 * @param {Routing | null | undefined} routing
 * @returns {{cable: string | null}} */
export function streamMixState(routing) {
  return { cable: routing?.stream_mix?.second_cable ?? null };
}

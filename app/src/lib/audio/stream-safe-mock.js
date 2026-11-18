// Deterministic examples for the browser preview; never modifies Windows settings.
// Scenarios: `clear` (only the Listen note), `warnings` (checks that could not complete),
// `problems` (routing that leaks into the stream, plus monitoring notes) and `all`.
// Per-app output routing is simulated on top: `routing.status` picks supported / unsupported /
// pending, `routing.secondCable` the Stream mix cable and `routing.overrides` (pid -> output id)
// the apps sent to another output. System sounds are never routable.

const HEADPHONES = { id: 'mock-headphones', name: 'Headphones (Fifine K688 USB Audio Monitor Output)' };
const SPEAKERS = { id: 'mock-speakers', name: 'Speakers (Realtek High Definition Audio)' };
const CABLE = { id: 'mock-cable', name: 'CABLE Input (VB-Audio Virtual Cable)' };
const SECOND_CABLE_NAME = 'CABLE-B Input (VB-Audio Cable B)';
const MOCK_WINDOWS_BUILD = 26100;
const UNSUPPORTED_REASON = 'IAudioPolicyConfig: interface not found (0x80004002)';
const APP_PIDS = { chrome: 4100, discord: 4200, spotify: 4300 };

/** Outputs an app can be sent to; the cable is the virtual one. */
export const MOCK_TARGETS = [
  { id: HEADPHONES.id, name: HEADPHONES.name, is_virtual: false },
  { id: SPEAKERS.id, name: SPEAKERS.name, is_virtual: false },
  { id: CABLE.id, name: CABLE.name, is_virtual: true },
];
const MOCK_ROUTABLE_PIDS = Object.values(APP_PIDS);

/** @typedef {{status?: 'supported' | 'unsupported' | 'pending', secondCable?: boolean, overrides?: Record<number, string>}} MockRouting */

/** @param {string} code @param {string} message */
const serviceError = (code, message) => ({ code, message });

/** Overrides after sending `pid` to `endpointId` (`null` = back to the Windows default). Rejects
 * like the backend: unsupported Windows, a process that is not routable, an unknown output.
 * @param {Record<number, string>} overrides @param {number} pid @param {string | null} endpointId
 * @param {'supported' | 'unsupported' | 'pending'} [status] */
export function setMockRoute(overrides, pid, endpointId, status = 'supported') {
  if (status !== 'supported') throw serviceError('audio.route_unsupported', 'Per-app routing is not available.');
  if (!MOCK_ROUTABLE_PIDS.includes(pid)) throw serviceError('audio.route_not_routable', `Process ${pid} cannot be routed.`);
  if (endpointId === null) {
    const { [pid]: _removed, ...rest } = overrides;
    return rest;
  }
  if (!MOCK_TARGETS.some(target => target.id === endpointId)) throw serviceError('audio.route_unknown_device', `Unknown output ${endpointId}.`);
  return { ...overrides, [pid]: endpointId };
}

/** @param {string} code @param {'info' | 'warning' | 'problem'} severity @param {string} action @param {string | null} [detail] */
const finding = (code, severity, action, detail = null) => ({ code: `stream_safe.${code}`, severity, action, detail });

/** @param {string} scenario @param {boolean} mode @param {number} [tick] @param {boolean} [voice] @param {boolean} [soundboard] @param {MockRouting} [routing] */
export function mockSnapshot(scenario, mode = false, tick = 0, voice = true, soundboard = true, routing = {}) {
  const { status = 'supported', secondCable = false, overrides = {} } = routing;
  const routed = status === 'supported' ? overrides : {};
  const warnings = scenario === 'warnings' || scenario === 'all';
  const problems = scenario === 'problems' || scenario === 'all';
  const findings = [];
  if (problems) findings.push(finding('cable_shared', 'problem', 'retry_exclusive'));
  if (warnings && !problems) findings.push(finding('cable_unknown', 'warning', 'inspect_cable'));
  if (problems) findings.push(finding('default_output_virtual', 'problem', 'use_physical_output'));
  if (warnings) findings.push(finding('communications_unknown', 'warning', 'inspect_output', 'GetDefaultAudioEndpoint 0x80070490: Element not found.'));
  if (problems) findings.push(finding('communications_app_virtual', 'problem', 'use_physical_output'));
  if (warnings) findings.push(finding('sessions_incomplete', 'warning', 'none', `${SPEAKERS.name}: session manager: 0x88890004`));
  if (problems && voice && !mode) findings.push(finding('voice_monitor', 'info', 'disable_voice_monitor'));
  if (problems && soundboard && !mode) findings.push(finding('soundboard_monitor', 'info', 'disable_soundboard_monitor'));
  if (problems) findings.push(finding('listen_enabled', 'problem', 'disable_listen', `Fifine K688 → ${SPEAKERS.name}`));
  else findings.push(finding('listen_unknown', 'info', 'inspect_listen'));

  /** @param {number} pid @param {boolean} system */
  const routeOf = (pid, system) => {
    const target = MOCK_TARGETS.find(item => item.id === routed[pid]);
    const notRoutable = system ? 'system_sounds' : status === 'supported' ? null : status;
    return { routable: !notRoutable, override_id: target?.id ?? null, override_name: target?.name ?? null, not_routable: notRoutable };
  };
  const session = (/** @type {keyof typeof APP_PIDS | string} */ id, /** @type {{id: string, name: string}} */ base, /** @type {string | null} */ executable, /** @type {string} */ name, /** @type {number} */ level) => {
    const pid = executable ? APP_PIDS[/** @type {keyof typeof APP_PIDS} */ (id)] : 0;
    const route = routeOf(pid, !executable);
    const device = MOCK_TARGETS.find(item => item.id === route.override_id) ?? base;
    return { endpoint_id: device.id, endpoint_name: device.name, instance_id: id, pid, executable, display_name: name, system_sounds: !executable, icon_png: null, state: 'active', level, route };
  };
  const wave = (/** @type {number} */ base, /** @type {number} */ speed) => Math.max(0, base + 0.2 * Math.sin(tick * speed));
  const sessions = [
    session('chrome', HEADPHONES, 'chrome.exe', 'Google Chrome', wave(0.35, 1)),
    session('discord', problems ? CABLE : HEADPHONES, 'Discord.exe', 'Discord', wave(0.25, 0.7)),
    session('spotify', SPEAKERS, 'Spotify.exe', '', wave(0.15, 1.3)),
    session('system-a', HEADPHONES, null, '', 0.1),
    session('system-b', SPEAKERS, null, '', 0.05),
  ];
  const routedToCable = sessions.filter(item => item.route.override_id === CABLE.id).map(item => item.display_name || item.executable?.replace(/\.exe$/i, ''));
  if (routedToCable.length > 0) findings.push(finding('app_routed_virtual', 'warning', 'none', routedToCable.join(', ')));
  const defaultOutput = problems ? CABLE : HEADPHONES;
  return {
    stream_mode_active: mode,
    cable_mode: problems ? 'shared' : warnings ? 'unknown' : 'exclusive',
    default_output_virtual: problems,
    communications_output_virtual: warnings ? null : false,
    communications_app_virtual: problems,
    listen: problems ? true : null,
    default_output_id: defaultOutput.id,
    devices: MOCK_TARGETS.map(target => ({ id: target.id, name: target.name, flow: 'render', is_default: target.id === defaultOutput.id, kind: target.is_virtual ? 'virtual_cable' : 'other' })),
    device_error: null,
    session_error: null,
    sessions_complete: !warnings,
    enumeration_failures: warnings ? [`${SPEAKERS.name}: session manager: 0x88890004`] : [],
    communications_executables: [],
    findings,
    sessions,
    routing: {
      status,
      build: status === 'supported' ? MOCK_WINDOWS_BUILD : null,
      variant: status === 'supported' ? '21h2' : null,
      reason: status === 'unsupported' ? UNSUPPORTED_REASON : null,
      targets: status === 'supported' ? MOCK_TARGETS : [],
      stream_mix: { second_cable: secondCable ? SECOND_CABLE_NAME : null, available: false },
    },
  };
}

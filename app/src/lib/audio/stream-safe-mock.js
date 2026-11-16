// Deterministic examples for the browser preview; never modifies Windows settings.
// Scenarios: `clear` (only the Listen note), `warnings` (checks that could not complete),
// `problems` (routing that leaks into the stream, plus monitoring notes) and `all`.

const HEADPHONES = { id: 'mock-headphones', name: 'Headphones (Fifine K688 USB Audio Monitor Output)' };
const SPEAKERS = { id: 'mock-speakers', name: 'Speakers (Realtek High Definition Audio)' };
const CABLE = { id: 'mock-cable', name: 'CABLE Input (VB-Audio Virtual Cable)' };

/** @param {string} code @param {'info' | 'warning' | 'problem'} severity @param {string} action @param {string | null} [detail] */
const finding = (code, severity, action, detail = null) => ({ code: `stream_safe.${code}`, severity, action, detail });

/** @param {string} scenario @param {boolean} mode */
export function mockSnapshot(scenario, mode = false, tick = 0, voice = true, soundboard = true) {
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
  findings.push(finding('listen_unknown', 'info', 'inspect_listen'));

  const session = (/** @type {string} */ id, /** @type {{id: string, name: string}} */ device, /** @type {string | null} */ executable, /** @type {string} */ name, /** @type {number} */ level) =>
    ({ endpoint_id: device.id, endpoint_name: device.name, instance_id: id, pid: executable ? 100 + id.length : 0, executable, display_name: name, system_sounds: !executable, icon_png: null, state: 'active', level });
  const wave = (/** @type {number} */ base, /** @type {number} */ speed) => Math.max(0, base + 0.2 * Math.sin(tick * speed));
  return {
    stream_mode_active: mode,
    cable_mode: problems ? 'shared' : warnings ? 'unknown' : 'exclusive',
    default_output_virtual: problems,
    communications_output_virtual: warnings ? null : false,
    communications_app_virtual: problems,
    listen: null,
    devices: [],
    device_error: null,
    session_error: null,
    sessions_complete: !warnings,
    enumeration_failures: warnings ? [`${SPEAKERS.name}: session manager: 0x88890004`] : [],
    communications_executables: [],
    findings,
    sessions: [
      session('chrome', HEADPHONES, 'chrome.exe', 'Google Chrome', wave(0.35, 1)),
      session('discord', problems ? CABLE : HEADPHONES, 'Discord.exe', 'Discord', wave(0.25, 0.7)),
      session('spotify', SPEAKERS, 'Spotify.exe', '', wave(0.15, 1.3)),
      session('system-a', HEADPHONES, null, '', 0.1),
      session('system-b', SPEAKERS, null, '', 0.05),
    ],
  };
}

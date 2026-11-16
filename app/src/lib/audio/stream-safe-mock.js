// Deterministic examples only; never modifies Windows settings.
/** @param {string} scenario @param {boolean} mode */
export function mockSnapshot(scenario, mode = false, tick = 0, voice = true, soundboard = true) {
  const finding = (/** @type {string} */ code, /** @type {string} */ action) => ({ code: `stream_safe.${code}`, severity: code === 'voice_monitor' || code === 'soundboard_monitor' ? 'info' : 'warning', action });
  const findings = [];
  if (scenario === 'all') {
    findings.push(finding('cable_shared', 'retry_exclusive'), finding('communications_virtual', 'use_physical_output'), finding('default_output_virtual', 'use_physical_output'));
    if (voice && !mode) findings.push(finding('voice_monitor', 'disable_voice_monitor'));
    if (soundboard && !mode) findings.push(finding('soundboard_monitor', 'disable_soundboard_monitor'));
    findings.push(finding('listen_enabled', 'disable_listen'));
  }
  if (scenario === 'shared') findings.push(finding('cable_shared', 'retry_exclusive'));
  if (scenario === 'unknown') findings.push(finding('cable_unknown', 'inspect_cable'));
  if (scenario === 'routing') findings.push(finding('default_output_virtual', 'use_physical_output'));
  if (scenario === 'clear') findings.push({ ...finding('listen_unknown', 'inspect_listen'), severity: 'info' });
  else if (scenario !== 'all') findings.push(finding('listen_unknown', 'inspect_listen'), finding('communications_unknown', 'inspect_output'));
  if (scenario !== 'routing' && scenario !== 'all' && scenario !== 'clear') findings.push(finding('default_output_unknown', 'inspect_output'));
  return { stream_mode_active: mode, cable_mode: scenario === 'unknown' ? 'unknown' : scenario === 'shared' || scenario === 'all' ? 'shared' : 'exclusive', default_output_virtual: scenario === 'routing' || scenario === 'all' ? true : scenario === 'clear' ? false : null, communications_virtual: scenario === 'all' ? true : scenario === 'clear' ? false : null, listen: scenario === 'all' ? true : null, devices: [], device_error: null, sessions_complete: scenario === 'clear', findings, session_error: null, sessions: [
    { endpoint_id: 'mock-output', endpoint_name: 'Mock headphones', instance_id: 'mock-browser', pid: 100, executable: 'browser.exe', display_name: 'Browser (mock)', icon_png: null, state: 'active', level: 0.35 + 0.2 * Math.sin(tick) },
    { endpoint_id: 'mock-cable', endpoint_name: 'Mock CABLE Input', instance_id: 'mock-app', pid: 101, executable: 'game.exe', display_name: 'Game (mock)', icon_png: null, state: 'active', level: 0.25 + 0.15 * Math.sin(tick * 0.7) },
    ...(scenario === 'clear' ? [
      { endpoint_id: 'mock-output', endpoint_name: 'Mock headphones', instance_id: 'mock-system-1', pid: 0, executable: null, display_name: '', icon_png: null, state: 'active', level: 0.2 },
      { endpoint_id: 'mock-output', endpoint_name: 'Mock headphones', instance_id: 'mock-system-2', pid: 0, executable: null, display_name: '', icon_png: null, state: 'active', level: 0.1 },
    ] : []),
  ] };
}

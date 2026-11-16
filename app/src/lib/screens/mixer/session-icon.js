/** @param {number[] | null | undefined} bytes */
export function pngDataUrl(bytes) {
  const signature = [137, 80, 78, 71, 13, 10, 26, 10];
  if (!Array.isArray(bytes) || bytes.length < signature.length ||
      !signature.every((value, index) => bytes[index] === value) ||
      !bytes.every(value => Number.isInteger(value) && value >= 0 && value <= 255)) return null;
  let binary = '';
  for (let i = 0; i < bytes.length; i += 8192) binary += String.fromCharCode(...bytes.slice(i, i + 8192));
  return `data:image/png;base64,${btoa(binary)}`;
}

/** Friendly name: the backend's name (file description when it has one), else the
 * executable without `.exe`, else the localized fallback. Resource references are never shown.
 * @param {{display_name?: string | null, executable?: string | null}} session @param {string} fallback */
export function sessionName(session, fallback) {
  const display = session.display_name?.trim();
  if (display && !display.startsWith('@')) return display;
  return session.executable?.trim().split(/[\\/]/).pop()?.replace(/\.exe$/i, '') || fallback;
}

/** @param {{system_sounds?: boolean, pid: number, display_name?: string | null}} session */
export function isSystemSession(session) {
  return !!session.system_sounds || session.pid === 0 || !!session.display_name?.trim().startsWith('@');
}

/** One card per application session, and one card for every Windows "System sounds"
 * session whatever its output; `devices` lists each output the card covers.
 * @param {import('$lib/audio/stream-safe.svelte').StreamSafeSession[]} sessions */
export function groupSessions(sessions) {
  /** @type {(import('$lib/audio/stream-safe.svelte').StreamSafeSession & {id: string, system: boolean, devices: string[]})[]} */
  const result = [];
  for (const session of sessions) {
    const system = isSystemSession(session);
    const id = system ? 'system' : `${session.endpoint_id}:${session.instance_id}`;
    const existing = system ? result.find(item => item.id === id) : undefined;
    if (existing) {
      existing.level = Math.max(existing.level, session.level);
      if (session.endpoint_name && !existing.devices.includes(session.endpoint_name)) existing.devices.push(session.endpoint_name);
    } else {
      result.push({ ...session, id, system, executable: system ? null : session.executable, devices: session.endpoint_name ? [session.endpoint_name] : [] });
    }
  }
  return result;
}

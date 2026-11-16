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

/** @param {{display_name?: string | null, executable?: string | null}} session @param {string} fallback */
export function sessionName(session, fallback) {
  const display = session.display_name?.trim();
  if (display && !display.startsWith('@')) return display;
  return session.executable?.trim().split(/[\\/]/).pop()?.replace(/\.exe$/i, '') || fallback;
}

/** @param {{pid: number, display_name?: string | null}} session */
export function isSystemSession(session) {
  return session.pid === 0 || !!session.display_name?.trim().startsWith('@');
}

/** @param {import('$lib/audio/stream-safe.svelte').StreamSafeSession[]} sessions */
export function groupSessions(sessions) {
  /** @type {(import('$lib/audio/stream-safe.svelte').StreamSafeSession & {id: string})[]} */
  const result = [];
  for (const session of sessions) {
    const system = isSystemSession(session);
    const id = system ? 'system' : `${session.endpoint_id}:${session.instance_id}`;
    const existing = system ? result.find(item => item.id === id) : undefined;
    if (existing) {
      existing.level = Math.max(existing.level, session.level);
      const names = new Set([...(existing.endpoint_name?.split(', ') ?? []), session.endpoint_name].filter(Boolean));
      existing.endpoint_name = [...names].join(', ');
    }
    else result.push({ ...session, ...(system ? { pid: 0 } : {}), id });
  }
  return result;
}

// Demand-scoped controller. A failed observation never retains a stale safe result.
/** @param {{listen: (cb: (s: any) => void) => Promise<() => void>, visible: (enabled: boolean) => Promise<any>, snapshot: () => Promise<any>, toggle: () => Promise<any>}} api
 * @param {(s: {status: 'unknown' | 'observed', snapshot: any}) => void} update */
export function createStreamSafeController(api, update) {
  let running = false;
  let unlisten = () => {};
  const unknown = () => update({ status: 'unknown', snapshot: null });
  /** @param {any} snapshot */
  const observed = (snapshot) => {
    if (!running) return;
    if (!snapshot || !Array.isArray(snapshot.sessions) || !Array.isArray(snapshot.findings) || typeof snapshot.stream_mode_active !== 'boolean') { unknown(); return; }
    update({ status: 'observed', snapshot });
  };
  return {
    async start() {
      running = true;
      unknown();
      try {
        const off = await api.listen(observed);
        if (!running) { off(); return; }
        unlisten = off;
        await api.visible(true);
        if (!running) { await api.visible(false); return; }
        observed(await api.snapshot());
      } catch { if (running) unknown(); }
    },
    async stop() {
      running = false;
      unlisten();
      try { await api.visible(false); } catch { /* already unknown */ }
      unknown();
    },
    async toggle() {
      try { const result = await api.toggle(); if (result) observed(result); }
      catch { unknown(); }
    },
  };
}

/** Completed checks only; Listen may remain unverified and must be disclosed.
 * @param {import('./stream-safe.svelte').StreamSafeSnapshot | null} snapshot */
export function checksClear(snapshot) {
  return !!snapshot && snapshot.cable_mode === 'exclusive' && snapshot.communications_virtual === false &&
    snapshot.default_output_virtual === false && (snapshot.listen === false || snapshot.listen === null) && snapshot.sessions_complete === true &&
    !snapshot.device_error && !snapshot.session_error && Array.isArray(snapshot.findings) &&
    snapshot.findings.every(f => f.code === 'stream_safe.listen_unknown');
}

/** Never label missing or incomplete observations safe.
 * @param {import('./stream-safe.svelte').StreamSafeSnapshot | null} snapshot */
export function indicatorStatus(snapshot) {
  if (!snapshot || !Array.isArray(snapshot.findings)) return 'unknown';
  if (checksClear(snapshot) && snapshot.listen == null) return 'unknown';
  if (snapshot.findings?.some(f => f.severity === 'warning')) return 'warning';
  if (snapshot.findings.some(f => f.severity !== 'info' || !['stream_safe.voice_monitor', 'stream_safe.soundboard_monitor'].includes(f.code))) return 'unknown';
  if (snapshot.cable_mode !== 'exclusive' || snapshot.listen !== false || snapshot.communications_virtual !== false || snapshot.default_output_virtual !== false || snapshot.sessions_complete !== true || snapshot.device_error || snapshot.session_error || !Array.isArray(snapshot.findings)) return 'unknown';
  return 'clear';
}

/** @param {string} action @param {{voice: (enabled: boolean) => Promise<any>, getMix: () => Promise<any>, setMix: (mix: any) => Promise<any>}} api */
export async function fixMonitor(action, api) {
  if (action === 'disable_voice_monitor') await api.voice(false);
  else if (action === 'disable_soundboard_monitor') await api.setMix({ ...await api.getMix(), monitor_enabled: false });
}

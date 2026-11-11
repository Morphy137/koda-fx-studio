/** Minimum time between two backend calls triggered by dragging a slider. */
export const SLIDER_SEND_INTERVAL_MS = 50;

/** Calls `send` at most once per interval while always delivering the latest value. */
export function createThrottle<T>(send: (value: T) => Promise<unknown>, intervalMs: number) {
  let timer: ReturnType<typeof setTimeout> | null = null;
  let pending: { value: T } | null = null;

  function release() {
    timer = null;
    if (pending === null) return;
    const { value } = pending;
    pending = null;
    dispatch(value);
  }

  function dispatch(value: T) {
    void send(value);
    timer = setTimeout(release, intervalMs);
  }

  return (value: T) => {
    if (timer === null) {
      dispatch(value);
      return;
    }
    pending = { value };
  };
}

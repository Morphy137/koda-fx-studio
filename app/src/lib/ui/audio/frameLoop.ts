// A requestAnimationFrame loop that sleeps when there is nothing to animate,
// when the tab is hidden, when the element is scrolled out of view, or when
// the caller disables it. `kick()` wakes it up again.

/** dt used for the first frame after the loop wakes, so ballistics start moving immediately. */
const FIRST_FRAME_MS = 16;
/** Longest dt passed to a step; protects ballistics from huge jumps after a stall. */
const MAX_FRAME_MS = 100;

export interface FrameLoop {
  /** Ensures a frame will run (no-op while already running, hidden or disabled). */
  kick(): void;
  dispose(): void;
}

export interface FrameLoopOptions {
  /** Return false to park the loop (for example an `active` prop). */
  enabled?: () => boolean;
}

/**
 * `step` advances state and draws. It returns true while it still needs further
 * frames; returning false lets the loop go idle until the next `kick()`.
 */
export function createFrameLoop(
  element: Element,
  step: (dtMs: number) => boolean,
  options: FrameLoopOptions = {},
): FrameLoop {
  let frame = 0;
  let lastTime = 0;
  let onScreen = true;

  const canRun = () => onScreen && !document.hidden && (options.enabled?.() ?? true);

  function tick(now: number) {
    frame = 0;
    const dt = lastTime === 0 ? FIRST_FRAME_MS : Math.min(now - lastTime, MAX_FRAME_MS);
    lastTime = now;
    const wantsMore = step(dt);
    if (wantsMore && canRun()) frame = requestAnimationFrame(tick);
    else lastTime = 0;
  }

  function kick() {
    if (frame !== 0 || !canRun()) return;
    lastTime = 0;
    frame = requestAnimationFrame(tick);
  }

  function cancel() {
    if (frame !== 0) cancelAnimationFrame(frame);
    frame = 0;
    lastTime = 0;
  }

  const observer = new IntersectionObserver((entries) => {
    onScreen = entries[entries.length - 1]?.isIntersecting ?? true;
    if (onScreen) kick();
    else cancel();
  });
  observer.observe(element);

  function onVisibilityChange() {
    if (document.hidden) cancel();
    else kick();
  }
  document.addEventListener("visibilitychange", onVisibilityChange);

  return {
    kick,
    dispose() {
      cancel();
      observer.disconnect();
      document.removeEventListener("visibilitychange", onVisibilityChange);
    },
  };
}

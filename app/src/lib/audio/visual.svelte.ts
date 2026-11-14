// Visualiser store: switches the backend's spectrum/waveform producer on only while something
// visible draws it, and fans the ~30 Hz frames out to subscribers.
//
// Usage from a component that draws frames:
//   onMount(() => { const release = visual.use(); const stop = visual.subscribe(draw); ... });
// or call `visual.acquire()` / `visual.release()` in pairs. The backend flag is on while the
// reference count is above zero AND the window is visible (document visibility).
//
// Frames are NOT stored in Svelte state: subscribers receive each frame synchronously and push it
// into canvas components (`WaveformScope.pushMany`, the `bands` prop of `SpectrumBars`), so a frame
// never re-renders a component tree.
import { audioApi, onVisual } from "./api";
import { attempt, reportError } from "./errors";
import type { UnlistenFn } from "./backend";
import type { VisualFrame, VisualLayout } from "./types";

/** Pause between two corrective requests when the backend flag disagrees with the wanted one. */
const RECONCILE_INTERVAL_MS = 1000;

export type VisualListener = (frame: VisualFrame) => void;

export class VisualStore {
  /** Axis data of the spectrum (band edges, floor); null until loaded. */
  layout = $state.raw<VisualLayout | null>(null);

  #references = $state(0);
  #windowVisible = $state(true);
  #listeners = new Set<VisualListener>();
  #unlisten: UnlistenFn | null = null;
  #requested = false;
  #inFlight = false;
  #lastReconcile = 0;
  #disposed = false;

  /** True while frames are wanted: something draws them and the window is visible. */
  active = $derived(this.#references > 0 && this.#windowVisible);

  /** Whether the window is on screen (drives the `active` prop of canvas components). */
  get windowVisible(): boolean {
    return this.#windowVisible;
  }

  async init(): Promise<void> {
    this.#disposed = false;
    this.#windowVisible = document.visibilityState !== "hidden";
    document.addEventListener("visibilitychange", this.#onVisibility);
    const unlisten = await onVisual((frame) => this.#dispatch(frame));
    if (this.#disposed) {
      unlisten();
      return;
    }
    this.#unlisten = unlisten;
    const layout = await attempt(() => audioApi.visualLayout());
    if (layout.ok) this.layout = layout.value;
    this.#push();
  }

  dispose(): void {
    this.#disposed = true;
    document.removeEventListener("visibilitychange", this.#onVisibility);
    this.#unlisten?.();
    this.#unlisten = null;
    this.#listeners.clear();
    this.#references = 0;
    this.#push();
  }

  /** Registers a visible consumer; the visualiser runs until every one has released. */
  acquire(): void {
    this.#references += 1;
    this.#push();
  }

  release(): void {
    this.#references = Math.max(0, this.#references - 1);
    this.#push();
  }

  /** `acquire()` that returns its matching `release()` (convenient in `onMount`). */
  use(): () => void {
    this.acquire();
    let released = false;
    return () => {
      if (released) return;
      released = true;
      this.release();
    };
  }

  /** Receives every frame; returns the unsubscribe function. */
  subscribe(listener: VisualListener): () => void {
    this.#listeners.add(listener);
    return () => this.#listeners.delete(listener);
  }

  /** Called with every engine snapshot: repairs a backend flag that drifted from the wanted one. */
  reconcile(backendFlag: boolean): void {
    if (backendFlag === this.#wanted() || this.#inFlight) return;
    const now = performance.now();
    if (now - this.#lastReconcile < RECONCILE_INTERVAL_MS) return;
    this.#lastReconcile = now;
    this.#push(true);
  }

  #wanted(): boolean {
    return this.#references > 0 && this.#windowVisible;
  }

  #onVisibility = (): void => {
    this.#windowVisible = document.visibilityState !== "hidden";
    this.#push();
  };

  #dispatch(frame: VisualFrame): void {
    for (const listener of this.#listeners) listener(frame);
  }

  #push(force = false): void {
    const wanted = this.#wanted();
    if (!force && wanted === this.#requested) return;
    this.#requested = wanted;
    this.#inFlight = true;
    void attempt(() => audioApi.setVisualizer(wanted)).then((result) => {
      this.#inFlight = false;
      if (!result.ok) reportError(result.error);
    });
  }
}

export const visual = new VisualStore();

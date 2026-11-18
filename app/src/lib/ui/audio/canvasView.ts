// Wires a <canvas> to a ResizeObserver (crisp on high-DPI screens), the token
// palette (re-read on theme change) and a sleeping frame loop.

import { createFrameLoop, type FrameLoop } from "./frameLoop";
import { readPalette, watchPalette, type Palette } from "./palette";

/** Mutable view handed to the draw step. The same object is reused every frame. */
export interface CanvasView {
  ctx: CanvasRenderingContext2D;
  /** CSS pixel size. */
  width: number;
  height: number;
  palette: Palette;
}

export interface CanvasViewOptions {
  /** Advance state and draw; return true while more frames are needed. */
  step: (view: CanvasView, dtMs: number) => boolean;
  /** Return false to park the animation loop. */
  enabled?: () => boolean;
}

export interface CanvasViewHandle extends FrameLoop {
  readonly view: CanvasView;
}

/** Resets the transform for the device pixel ratio and clears the canvas. Call at the start of a draw. */
export function beginFrame(view: CanvasView, canvas: HTMLCanvasElement): void {
  const ratio = canvas.width / Math.max(view.width, 1);
  view.ctx.setTransform(ratio, 0, 0, ratio, 0, 0);
  view.ctx.clearRect(0, 0, view.width, view.height);
}

export function attachCanvasView(canvas: HTMLCanvasElement, options: CanvasViewOptions): CanvasViewHandle {
  const ctx = canvas.getContext("2d");
  if (!ctx) throw new Error("2D canvas is not available");

  const view: CanvasView = { ctx, width: 0, height: 0, palette: readPalette(canvas) };
  const loop = createFrameLoop(
    canvas,
    (dtMs) => {
      if (view.width === 0 || view.height === 0) return false;
      beginFrame(view, canvas);
      return options.step(view, dtMs);
    },
    { enabled: options.enabled },
  );

  const resizeObserver = new ResizeObserver((entries) => {
    const rect = entries[entries.length - 1].contentRect;
    const ratio = window.devicePixelRatio || 1;
    view.width = rect.width;
    view.height = rect.height;
    canvas.width = Math.max(1, Math.round(rect.width * ratio));
    canvas.height = Math.max(1, Math.round(rect.height * ratio));
    loop.kick();
  });
  resizeObserver.observe(canvas);

  const stopWatching = watchPalette(canvas, (palette) => {
    view.palette = palette;
    loop.kick();
  });

  return {
    view,
    kick: loop.kick,
    dispose() {
      stopWatching();
      resizeObserver.disconnect();
      loop.dispose();
    },
  };
}

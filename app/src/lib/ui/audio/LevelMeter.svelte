<script lang="ts">
  // Peak + RMS level meter drawn on a canvas. Inputs arrive ~30 times a second; the
  // component smooths them to 60 fps with attack / release ballistics and a held peak marker.
  // The bar holds only the track, the zones, the fill and the markers; the optional dB scale is
  // drawn outside it (below a horizontal bar, beside a vertical one) as static DOM.
  import type { HTMLAttributes } from "svelte/elements";
  import { ballisticStep, LEVEL_ATTACK_MS, LEVEL_RELEASE_MS, PEAK_FALL_DB_PER_S, PEAK_HOLD_MS, PeakHold } from "./ballistics";
  import { attachCanvasView, type CanvasView, type CanvasViewHandle } from "./canvasView";
  import { clipInner, fillExtentPath, withMeterShape } from "./meterShape";
  import { dbToNorm, finiteDb } from "./scales";

  interface Props extends Omit<HTMLAttributes<HTMLDivElement>, "children"> {
    /** RMS level in dBFS (the solid bar). */
    rmsDb?: number;
    /** Peak level in dBFS (the thin held marker). */
    peakDb?: number;
    orientation?: "vertical" | "horizontal";
    minDb?: number;
    maxDb?: number;
    /** Green turns yellow here. */
    warnDb?: number;
    /** Yellow turns red here. */
    dangerDb?: number;
    /** A peak at or above this latches the clip indicator. */
    clipDb?: number;
    /** Draw a dBFS scale outside the bar. */
    scale?: boolean;
    /** Scale positions in dB; every 12 dB from `minDb` to `maxDb` by default. */
    scaleMarks?: number[];
    /** Digits for a scale mark. */
    formatScale?: (db: number) => string;
    /** Latched clip state; click the indicator to clear it. */
    clipped?: boolean;
    /** Accessible name of the clip indicator button (supplied by the caller). Without it the indicator is not clickable. */
    clipLabel?: string;
    onclipreset?: () => void;
    /** Set false to park the animation loop. */
    active?: boolean;
  }

  const SCALE_STEP_DB = 12;
  const UNLIT_ALPHA = 0.2;
  const PEAK_MARKER_PX = 3;
  /** Rough advance of one scale digit (11 px monospace), used to hide labels that would collide. */
  const LABEL_CHAR_PX = 7;
  const LABEL_LINE_PX = 12;
  const LABEL_GAP_PX = 6;

  let {
    rmsDb = -120,
    peakDb = -120,
    orientation = "vertical",
    minDb = -60,
    maxDb = 0,
    warnDb = -18,
    dangerDb = -6,
    clipDb = -0.3,
    scale = false,
    scaleMarks,
    formatScale = (db: number) => String(db),
    clipped = $bindable(false),
    clipLabel,
    onclipreset,
    active = true,
    class: className,
    style,
    ...rest
  }: Props = $props();

  const vertical = $derived(orientation === "vertical");

  const marks = $derived.by(() => {
    if (scaleMarks) return scaleMarks.filter((db) => db >= minDb && db <= maxDb);
    const list: number[] = [];
    for (let db = minDb; db <= maxDb; db += SCALE_STEP_DB) list.push(db);
    return list;
  });

  let scaleSize = $state({ width: 0, height: 0 });
  const scaleExtent = $derived(vertical ? scaleSize.height : scaleSize.width);

  /** Marks with their position (0..1 along the bar) and whether their label fits without overlap. */
  const scaleItems = $derived.by(() => {
    const items = marks.map((db) => ({
      db,
      label: formatScale(db),
      norm: dbToNorm(db, minDb, maxDb),
      shown: false,
    }));
    // The loudest marks matter most: place labels from the top of the range downwards.
    const placed: { start: number; end: number }[] = [];
    for (const item of [...items].sort((a, b) => b.db - a.db)) {
      const size = vertical ? LABEL_LINE_PX : item.label.length * LABEL_CHAR_PX;
      const centre = (vertical ? 1 - item.norm : item.norm) * scaleExtent;
      const start = centre - size / 2 - LABEL_GAP_PX / 2;
      const end = centre + size / 2 + LABEL_GAP_PX / 2;
      if (placed.every((other) => end <= other.start || start >= other.end)) {
        item.shown = true;
        placed.push({ start, end });
      }
    }
    return items;
  });

  /** Tracks the scale element's size, which is the stretch along which labels have to fit. */
  function measure(node: HTMLElement) {
    const observer = new ResizeObserver(([entry]) => {
      scaleSize = { width: entry.contentRect.width, height: entry.contentRect.height };
    });
    observer.observe(node);
    return { destroy: () => observer.disconnect() };
  }

  let canvas: HTMLCanvasElement | undefined = $state();
  let handle: CanvasViewHandle | undefined;

  let primed = false;
  let rmsShown = -120;
  const peakMarker = new PeakHold(-120, PEAK_HOLD_MS, PEAK_FALL_DB_PER_S);
  // The unlit zone colouring never changes between frames, so it is drawn once per size / palette.
  let trackCanvas: HTMLCanvasElement | undefined;
  let trackKey = "";

  /** Fills [from, to] (0..1 along the meter) across the bar thickness. */
  function fillSpan(
    ctx: CanvasRenderingContext2D,
    isVertical: boolean,
    along: number,
    thick: number,
    from: number,
    to: number,
    color: string,
  ) {
    if (to <= from) return;
    ctx.fillStyle = color;
    if (isVertical) ctx.fillRect(0, along - to * along, thick, (to - from) * along);
    else ctx.fillRect(from * along, 0, (to - from) * along, thick);
  }

  function zoneColor(view: CanvasView, db: number): string {
    return db >= dangerDb ? view.palette.danger : db >= warnDb ? view.palette.warn : view.palette.ok;
  }

  function drawTrackZones(view: CanvasView, along: number, thick: number) {
    if (!canvas) return;
    const { palette } = view;
    const key = `${canvas.width}x${canvas.height}:${vertical}:${minDb}:${maxDb}:${warnDb}:${dangerDb}:${palette.ok}:${palette.warn}:${palette.danger}`;
    if (!trackCanvas || trackKey !== key) {
      trackCanvas ??= document.createElement("canvas");
      const ctx = trackCanvas.getContext("2d");
      if (!ctx) return;
      trackKey = key;
      trackCanvas.width = canvas.width;
      trackCanvas.height = canvas.height;
      const ratio = canvas.width / Math.max(view.width, 1);
      ctx.setTransform(ratio, 0, 0, ratio, 0, 0);
      ctx.clearRect(0, 0, view.width, view.height);
      ctx.save();
      clipInner(ctx, view.width, view.height);
      ctx.globalAlpha = UNLIT_ALPHA;
      const warn = dbToNorm(warnDb, minDb, maxDb);
      const danger = dbToNorm(dangerDb, minDb, maxDb);
      fillSpan(ctx, vertical, along, thick, 0, warn, palette.ok);
      fillSpan(ctx, vertical, along, thick, warn, danger, palette.warn);
      fillSpan(ctx, vertical, along, thick, danger, 1, palette.danger);
      ctx.restore();
    }
    view.ctx.drawImage(trackCanvas, 0, 0, view.width, view.height);
  }

  function step(view: CanvasView, dtMs: number): boolean {
    const rmsTarget = finiteDb(rmsDb, minDb);
    const peakTarget = finiteDb(peakDb, minDb);
    if (!primed) {
      primed = true;
      rmsShown = rmsTarget;
      peakMarker.reset(peakTarget);
    }
    rmsShown = ballisticStep(rmsShown, rmsTarget, dtMs, LEVEL_ATTACK_MS, LEVEL_RELEASE_MS);
    const marker = peakMarker.update(peakTarget, dtMs, minDb);

    const { ctx } = view;
    const along = vertical ? view.height : view.width;
    const thick = vertical ? view.width : view.height;
    const warn = dbToNorm(warnDb, minDb, maxDb);
    const danger = dbToNorm(dangerDb, minDb, maxDb);
    const level = dbToNorm(rmsShown, minDb, maxDb);

    drawTrackZones(view, along, thick);

    const litLength = level * along;
    if (litLength > 0.5) {
      ctx.save();
      if (vertical) fillExtentPath(ctx, 0, along - litLength, thick, litLength);
      else fillExtentPath(ctx, 0, 0, litLength, thick);
      ctx.clip();
      fillSpan(ctx, vertical, along, thick, 0, Math.min(level, warn), view.palette.ok);
      fillSpan(ctx, vertical, along, thick, warn, Math.min(level, danger), view.palette.warn);
      fillSpan(ctx, vertical, along, thick, danger, level, view.palette.danger);
      ctx.restore();
    }

    ctx.save();
    clipInner(ctx, view.width, view.height);
    const markerNorm = dbToNorm(marker, minDb, maxDb);
    const markerFrom = Math.min(Math.max(markerNorm - PEAK_MARKER_PX / along, 0), 1 - PEAK_MARKER_PX / along);
    fillSpan(ctx, vertical, along, thick, markerFrom, markerFrom + PEAK_MARKER_PX / along, zoneColor(view, marker));
    ctx.restore();

    return rmsShown !== rmsTarget || peakMarker.isMoving(peakTarget);
  }

  $effect(() => {
    if (!canvas) return;
    const created = attachCanvasView(canvas, { step, enabled: () => active });
    handle = created;
    return () => {
      created.dispose();
      handle = undefined;
      trackCanvas = undefined;
      trackKey = "";
    };
  });

  $effect(() => {
    void [rmsDb, peakDb, orientation, minDb, maxDb, warnDb, dangerDb, active];
    handle?.kick();
  });

  $effect(() => {
    if (peakDb >= clipDb) clipped = true;
  });

  function resetClip() {
    clipped = false;
    onclipreset?.();
  }
</script>

<div class={["level", orientation, className]} style={withMeterShape(style)} {...rest}>
  <div class="body">
    <div class="plate">
      <canvas bind:this={canvas}></canvas>
    </div>
    {#if scale}
      <div class="scale" aria-hidden="true" use:measure>
        {#each scaleItems as item (item.db)}
          <span class="mark" style="--at: {item.norm * 100}%">
            <span class="tick"></span>
            {#if item.shown}<span class="label">{item.label}</span>{/if}
          </span>
        {/each}
      </div>
    {/if}
  </div>
  {#if clipLabel !== undefined}
    <button class="clip" class:lit={clipped} type="button" aria-label={clipLabel} aria-pressed={clipped} onclick={resetClip}></button>
  {:else}
    <span class="clip" class:lit={clipped} aria-hidden="true"></span>
  {/if}
</div>

<style>
  .level {
    --thick: 16px;
    --clip: 10px;
    --tick: 4px;
    display: flex;
    gap: var(--s-1);
    box-sizing: border-box;
  }
  .vertical {
    flex-direction: column;
    height: var(--length, 160px);
  }
  .horizontal {
    flex-direction: row;
    width: var(--length, 200px);
  }

  .body {
    display: flex;
    flex: 1;
    gap: var(--s-1);
    min-width: 0;
    min-height: 0;
  }
  .vertical .body {
    flex-direction: row;
  }
  .horizontal .body {
    flex-direction: column;
  }

  .plate {
    flex: none;
    padding: var(--meter-inset);
    box-sizing: border-box;
    background: var(--sunken);
    border-radius: var(--meter-radius);
  }
  .vertical .plate {
    width: var(--thick);
  }
  .horizontal .plate {
    height: var(--thick);
  }
  canvas {
    display: block;
    width: 100%;
    height: 100%;
  }

  /* The scale spans the same stretch as the canvas (the track minus its inset), so ticks sit exactly on their dB. */
  .scale {
    position: relative;
    font-family: var(--font-mono);
    font-size: var(--fs-xs);
    font-variant-numeric: tabular-nums;
    line-height: 1;
    color: var(--ink-soft);
  }
  .vertical .scale {
    flex: none;
    width: 2.6em;
    margin-block: var(--meter-inset);
  }
  .horizontal .scale {
    height: calc(var(--tick) + 1.4em);
    margin-inline: var(--meter-inset);
  }

  .mark {
    position: absolute;
    display: flex;
    align-items: center;
  }
  .vertical .mark {
    top: calc(100% - var(--at));
    left: 0;
    gap: var(--s-1);
    transform: translateY(-50%);
  }
  .horizontal .mark {
    top: 0;
    left: var(--at);
    flex-direction: column;
    gap: 2px;
    transform: translateX(-50%);
  }
  .tick {
    flex: none;
    background: currentColor;
    opacity: 0.6;
  }
  .vertical .tick {
    width: var(--tick);
    height: 1px;
  }
  .horizontal .tick {
    width: 1px;
    height: var(--tick);
  }
  .label {
    white-space: nowrap;
  }

  .clip {
    position: relative;
    flex: none;
    padding: 0;
    border: 0;
    background: var(--sunken-2);
    border-radius: var(--r-xs);
    transition: background-color var(--dur-2) var(--ease-out);
  }
  .vertical .clip {
    order: -1;
    width: var(--thick);
    height: var(--clip);
  }
  .horizontal .clip {
    width: var(--clip);
    height: var(--thick);
  }
  .clip.lit {
    background: var(--danger);
    box-shadow: 0 var(--lift-1) 0 var(--danger-deep);
  }
  button.clip {
    cursor: pointer;
  }
  button.clip::after {
    content: "";
    position: absolute;
    inset: -11px -4px;
  }
  button.clip:focus-visible {
    outline: none;
    box-shadow: var(--focus-ring);
  }
</style>

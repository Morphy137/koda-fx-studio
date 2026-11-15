<script lang="ts">
  // Peak + RMS level meter drawn on a canvas. Inputs arrive ~30 times a second; the
  // component smooths them to 60 fps with attack / release ballistics and a held peak marker.
  import type { HTMLAttributes } from "svelte/elements";
  import { ballisticStep, LEVEL_ATTACK_MS, LEVEL_RELEASE_MS, PEAK_FALL_DB_PER_S, PEAK_HOLD_MS, PeakHold } from "./ballistics";
  import { attachCanvasView, type CanvasView, type CanvasViewHandle } from "./canvasView";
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
    /** Draw a dBFS scale. */
    scale?: boolean;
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
    scaleMarks = [-48, -36, -24, -12, -6, 0],
    formatScale = (db: number) => String(db),
    clipped = $bindable(false),
    clipLabel,
    onclipreset,
    active = true,
    class: className,
    ...rest
  }: Props = $props();

  const SCALE_GUTTER_VERTICAL_PX = 26;
  const SCALE_GUTTER_HORIZONTAL_PX = 14;
  const BAR_RADIUS_PX = 4;
  const UNLIT_ALPHA = 0.2;
  const PEAK_MARKER_PX = 3;
  const SCALE_FONT_PX = 10;
  const SCALE_TICK_PX = 3;
  const SCALE_LABEL_GAP_PX = 3;

  const vertical = $derived(orientation === "vertical");
  const gutter = $derived(scale ? (vertical ? SCALE_GUTTER_VERTICAL_PX : SCALE_GUTTER_HORIZONTAL_PX) : 0);
  const scaleLabels = $derived(scaleMarks.map((db) => formatScale(db)));

  let canvas: HTMLCanvasElement | undefined = $state();
  let handle: CanvasViewHandle | undefined;

  let primed = false;
  let rmsShown = -120;
  const peakMarker = new PeakHold(-120, PEAK_HOLD_MS, PEAK_FALL_DB_PER_S);
  let scaleCacheCanvas: HTMLCanvasElement | undefined;
  let scaleCacheCtx: CanvasRenderingContext2D | null = null;
  let scaleCacheKey = "";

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

  function ensureScaleCache(view: CanvasView, along: number, thick: number) {
    if (!canvas) return;
    const { palette } = view;
    const nextKey = `${canvas.width}x${canvas.height}:${vertical}:${gutter}:${minDb}:${maxDb}:${palette.onSunkenSoft}:${palette.fontMono}:${scaleMarks.join(",")}:${scaleLabels.join("|")}`;
    if (scaleCacheCanvas && scaleCacheKey === nextKey) return;

    if (!scaleCacheCanvas) {
      scaleCacheCanvas = document.createElement("canvas");
      scaleCacheCtx = scaleCacheCanvas.getContext("2d");
    }
    if (!scaleCacheCtx) return;

    scaleCacheKey = nextKey;
    scaleCacheCanvas.width = canvas.width;
    scaleCacheCanvas.height = canvas.height;
    const ratio = canvas.width / Math.max(view.width, 1);
    scaleCacheCtx.setTransform(ratio, 0, 0, ratio, 0, 0);
    scaleCacheCtx.clearRect(0, 0, view.width, view.height);

    scaleCacheCtx.font = `${SCALE_FONT_PX}px ${palette.fontMono}`;
    scaleCacheCtx.fillStyle = palette.onSunkenSoft;
    scaleCacheCtx.textBaseline = "middle";
    const half = SCALE_FONT_PX / 2;
    for (let index = 0; index < scaleMarks.length; index++) {
      const position = dbToNorm(scaleMarks[index], minDb, maxDb) * along;
      if (vertical) {
        const y = Math.min(Math.max(along - position, half), along - half);
        scaleCacheCtx.textAlign = "left";
        scaleCacheCtx.fillRect(thick, along - position - 0.5, SCALE_TICK_PX, 1);
        scaleCacheCtx.fillText(scaleLabels[index], thick + SCALE_TICK_PX + SCALE_LABEL_GAP_PX, y);
      } else {
        scaleCacheCtx.textAlign =
          position < half * 3 ? "left" : position > along - half * 3 ? "right" : "center";
        scaleCacheCtx.fillRect(position - 0.5, thick, 1, SCALE_TICK_PX);
        scaleCacheCtx.fillText(
          scaleLabels[index],
          position,
          thick + SCALE_TICK_PX + SCALE_FONT_PX / 2 + 1,
        );
      }
    }
  }

  function drawScale(view: CanvasView, along: number, thick: number) {
    ensureScaleCache(view, along, thick);
    if (scaleCacheCanvas) view.ctx.drawImage(scaleCacheCanvas, 0, 0, view.width, view.height);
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
    const thick = (vertical ? view.width : view.height) - gutter;
    const warn = dbToNorm(warnDb, minDb, maxDb);
    const danger = dbToNorm(dangerDb, minDb, maxDb);
    const level = dbToNorm(rmsShown, minDb, maxDb);

    ctx.save();
    ctx.beginPath();
    if (vertical) ctx.roundRect(0, 0, thick, along, BAR_RADIUS_PX);
    else ctx.roundRect(0, 0, along, thick, BAR_RADIUS_PX);
    ctx.clip();

    ctx.globalAlpha = UNLIT_ALPHA;
    fillSpan(ctx, vertical, along, thick, 0, warn, view.palette.ok);
    fillSpan(ctx, vertical, along, thick, warn, danger, view.palette.warn);
    fillSpan(ctx, vertical, along, thick, danger, 1, view.palette.danger);
    ctx.globalAlpha = 1;

    fillSpan(ctx, vertical, along, thick, 0, Math.min(level, warn), view.palette.ok);
    fillSpan(ctx, vertical, along, thick, warn, Math.min(level, danger), view.palette.warn);
    fillSpan(ctx, vertical, along, thick, danger, level, view.palette.danger);

    const markerNorm = dbToNorm(marker, minDb, maxDb);
    const markerFrom = Math.min(Math.max(markerNorm - PEAK_MARKER_PX / along, 0), 1 - PEAK_MARKER_PX / along);
    fillSpan(ctx, vertical, along, thick, markerFrom, markerFrom + PEAK_MARKER_PX / along, zoneColor(view, marker));
    ctx.restore();

    if (scale) drawScale(view, along, thick);

    return rmsShown !== rmsTarget || peakMarker.isMoving(peakTarget);
  }

  $effect(() => {
    if (!canvas) return;
    const created = attachCanvasView(canvas, { step, enabled: () => active });
    handle = created;
    return () => {
      created.dispose();
      handle = undefined;
      scaleCacheCanvas = undefined;
      scaleCacheCtx = null;
      scaleCacheKey = "";
    };
  });

  $effect(() => {
    void [rmsDb, peakDb, orientation, minDb, maxDb, warnDb, dangerDb, scale, scaleLabels, active];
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

<div
  class={["level", orientation, className]}
  class:with-scale={scale}
  style:--gutter="{gutter}px"
  {...rest}
>
  <div class="plate">
    <canvas bind:this={canvas}></canvas>
  </div>
  {#if clipLabel !== undefined}
    <button class="clip" class:lit={clipped} type="button" aria-label={clipLabel} aria-pressed={clipped} onclick={resetClip}></button>
  {:else}
    <span class="clip" class:lit={clipped} aria-hidden="true"></span>
  {/if}
</div>

<style>
  .level {
    --thick: 14px;
    --clip: 10px;
    display: flex;
    gap: var(--s-1);
  }
  .vertical {
    flex-direction: column;
    width: calc(var(--thick) + var(--gutter) + var(--s-1) * 2);
    height: var(--length, 160px);
  }
  .horizontal {
    flex-direction: row;
    align-items: stretch;
    width: var(--length, 200px);
    height: calc(var(--thick) + var(--gutter) + var(--s-1) * 2);
  }

  .plate {
    flex: 1;
    min-width: 0;
    min-height: 0;
    background: var(--sunken);
    border-radius: var(--r-xs);
    box-sizing: border-box;
  }
  .vertical .plate {
    padding-inline: var(--s-1);
  }
  .horizontal .plate {
    padding-block: var(--s-1);
  }
  canvas {
    display: block;
    width: 100%;
    height: 100%;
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
    height: var(--clip);
  }
  .horizontal .clip {
    width: var(--clip);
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

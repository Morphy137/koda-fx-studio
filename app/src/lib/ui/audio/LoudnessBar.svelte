<script lang="ts">
  // Horizontal LUFS bar with a target marker, a tolerance zone, and short-term / momentary readings.
  import type { HTMLAttributes } from "svelte/elements";
  import {
    ballisticStep,
    LOUDNESS_MOMENTARY_ATTACK_MS,
    LOUDNESS_MOMENTARY_RELEASE_MS,
    LOUDNESS_SHORT_ATTACK_MS,
    LOUDNESS_SHORT_RELEASE_MS,
  } from "./ballistics";
  import { attachCanvasView, type CanvasView, type CanvasViewHandle } from "./canvasView";
  import { clipInner, fillExtentPath, withMeterShape } from "./meterShape";
  import { dbToNorm, finiteDb } from "./scales";

  interface Props extends Omit<HTMLAttributes<HTMLDivElement>, "children"> {
    /** Short-term loudness in LUFS (the bar). */
    shortTermLufs?: number;
    /** Momentary loudness in LUFS (the thin marker). */
    momentaryLufs?: number;
    min?: number;
    max?: number;
    target?: number;
    /** Half-width of the tolerance zone around the target, in LU. */
    tolerance?: number;
    /** Tick positions in LUFS. */
    marks?: number[];
    showReadings?: boolean;
    /** Short caption in front of the short-term reading (supplied by the caller). */
    shortLabel?: string;
    momentaryLabel?: string;
    /** Reading text (digits by default). */
    format?: (lufs: number) => string;
    ariaLabel?: string;
    active?: boolean;
  }

  let {
    shortTermLufs = -70,
    momentaryLufs = -70,
    min = -40,
    max = 0,
    target = -16,
    tolerance = 1,
    marks = [-36, -30, -24, -18, -12, -6],
    showReadings = true,
    shortLabel,
    momentaryLabel,
    format = (lufs: number) => lufs.toFixed(1),
    ariaLabel,
    active = true,
    class: className,
    style,
    ...rest
  }: Props = $props();

  const TOLERANCE_ALPHA = 0.3;
  const MARK_ALPHA = 0.45;
  const MARK_HEIGHT_PX = 5;
  const MOMENTARY_WIDTH_PX = 3;
  const TARGET_WIDTH_PX = 2;
  /** Within this many tolerances of the target the bar turns yellow instead of red / blue. */
  const NEAR_TOLERANCES = 3;

  const shortText = $derived(format(shortTermLufs));
  const momentaryText = $derived(format(momentaryLufs));

  let canvas: HTMLCanvasElement | undefined = $state();
  let handle: CanvasViewHandle | undefined;
  let primed = false;
  let shortShown = -70;
  let momentaryShown = -70;

  function xOf(lufs: number, width: number): number {
    return dbToNorm(lufs, min, max) * width;
  }

  function barColor(view: CanvasView, lufs: number): string {
    const deviation = lufs - target;
    const distance = Math.abs(deviation);
    if (distance <= tolerance) return view.palette.ok;
    if (distance <= tolerance * NEAR_TOLERANCES) return view.palette.warn;
    return deviation > 0 ? view.palette.danger : view.palette.hues.blue.solid;
  }

  function step(view: CanvasView, dtMs: number): boolean {
    const shortTarget = finiteDb(shortTermLufs, min);
    const momentaryTarget = finiteDb(momentaryLufs, min);
    if (!primed) {
      primed = true;
      shortShown = shortTarget;
      momentaryShown = momentaryTarget;
    }
    shortShown = ballisticStep(shortShown, shortTarget, dtMs, LOUDNESS_SHORT_ATTACK_MS, LOUDNESS_SHORT_RELEASE_MS);
    momentaryShown = ballisticStep(
      momentaryShown,
      momentaryTarget,
      dtMs,
      LOUDNESS_MOMENTARY_ATTACK_MS,
      LOUDNESS_MOMENTARY_RELEASE_MS,
    );

    const { ctx, palette, width, height } = view;
    ctx.save();
    clipInner(ctx, width, height);

    const zoneStart = xOf(target - tolerance, width);
    ctx.globalAlpha = TOLERANCE_ALPHA;
    ctx.fillStyle = palette.ok;
    ctx.fillRect(zoneStart, 0, xOf(target + tolerance, width) - zoneStart, height);

    ctx.globalAlpha = MARK_ALPHA;
    ctx.fillStyle = palette.onSunkenSoft;
    for (let index = 0; index < marks.length; index++) {
      ctx.fillRect(xOf(marks[index], width) - 0.5, height - MARK_HEIGHT_PX, 1, MARK_HEIGHT_PX);
    }
    ctx.globalAlpha = 1;
    ctx.restore();

    const barEnd = xOf(shortShown, width);
    if (barEnd > 1) {
      ctx.fillStyle = barColor(view, shortShown);
      fillExtentPath(ctx, 0, 0, barEnd, height);
      ctx.fill();
    }

    ctx.save();
    clipInner(ctx, width, height);
    ctx.fillStyle = palette.onSunken;
    ctx.fillRect(xOf(target, width) - TARGET_WIDTH_PX / 2, 0, TARGET_WIDTH_PX, height);
    ctx.fillRect(xOf(momentaryShown, width) - MOMENTARY_WIDTH_PX / 2, 0, MOMENTARY_WIDTH_PX, height);
    ctx.restore();

    return shortShown !== shortTarget || momentaryShown !== momentaryTarget;
  }

  $effect(() => {
    if (!canvas) return;
    const created = attachCanvasView(canvas, { step, enabled: () => active });
    handle = created;
    return () => {
      created.dispose();
      handle = undefined;
    };
  });

  $effect(() => {
    void [shortTermLufs, momentaryLufs, min, max, target, tolerance, marks, active];
    handle?.kick();
  });
</script>

<div class={["loudness", className]} style={withMeterShape(style)} {...rest}>
  <div
    class="lane"
    role="meter"
    aria-label={ariaLabel}
    aria-valuemin={min}
    aria-valuemax={max}
    aria-valuenow={shortTermLufs}
    aria-valuetext={shortText}
  >
    <canvas bind:this={canvas}></canvas>
  </div>
  {#if showReadings}
    <div class="readings">
      <span class="reading">
        {#if shortLabel}<span class="caption">{shortLabel}</span>{/if}
        <span class="number">{shortText}</span>
      </span>
      <span class="reading">
        {#if momentaryLabel}<span class="caption">{momentaryLabel}</span>{/if}
        <span class="number soft">{momentaryText}</span>
      </span>
    </div>
  {/if}
</div>

<style>
  .loudness {
    display: flex;
    flex-direction: column;
    gap: var(--s-1);
    width: var(--length, 280px);
  }
  .lane {
    height: var(--thick, 24px);
    padding: var(--meter-inset);
    box-sizing: border-box;
    background: var(--sunken);
    border-radius: var(--meter-radius);
  }
  canvas {
    display: block;
    width: 100%;
    height: 100%;
  }
  .readings {
    display: flex;
    justify-content: space-between;
    gap: var(--s-3);
    font-family: var(--font-mono);
    font-size: var(--fs-sm);
    font-variant-numeric: tabular-nums;
    color: var(--ink);
  }
  .reading {
    display: inline-flex;
    align-items: baseline;
    gap: var(--s-2);
  }
  .caption {
    font-family: var(--font-display);
    font-stretch: var(--display-stretch);
    font-size: var(--fs-xs);
    letter-spacing: var(--display-tracking);
    text-transform: uppercase;
    color: var(--ink-soft);
  }
  .number {
    inline-size: 5ch;
    font-variant-numeric: tabular-nums;
    text-align: right;
    white-space: nowrap;
  }
  .soft {
    color: var(--ink-soft);
  }
</style>

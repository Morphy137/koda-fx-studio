<script lang="ts">
  // Spectrum display: N log-spaced band levels in dB as rounded bars or a filled curve,
  // optionally with a second overlaid set (input vs output) and a frequency axis.
  import type { HTMLAttributes } from "svelte/elements";
  import { ballisticStep, SPECTRUM_ATTACK_MS, SPECTRUM_RELEASE_MS } from "./ballistics";
  import { attachCanvasView, type CanvasView, type CanvasViewHandle } from "./canvasView";
  import type { Hue } from "./hue";
  import { dbToNorm, finiteDb } from "./scales";

  interface Props extends Omit<HTMLAttributes<HTMLDivElement>, "children"> {
    /** Band levels in dB. Assign a new array (or `$state.raw`) for each update. */
    bands?: ArrayLike<number>;
    /** Optional second set drawn behind the first (for example the input signal). */
    compare?: ArrayLike<number> | null;
    /** "bars" draws rounded columns, "curve" a filled smooth shape. (Named `variant`: `style` is the HTML attribute.) */
    variant?: "bars" | "curve";
    hue?: Hue;
    compareHue?: Hue;
    minDb?: number;
    maxDb?: number;
    axis?: boolean;
    /** Frequency of the first and last band centre. */
    minHz?: number;
    maxHz?: number;
    /** Frequencies that get a grid line and a label. */
    axisMarks?: number[];
    /** Label for an axis mark (digits by default). */
    formatHz?: (hz: number) => string;
    active?: boolean;
  }

  let {
    bands = [],
    compare = null,
    variant = "bars",
    hue = "accent",
    compareHue = "blue",
    minDb = -72,
    maxDb = 0,
    axis = false,
    minHz = 40,
    maxHz = 20000,
    axisMarks = [100, 1000, 10000],
    formatHz = (hz: number) => String(hz),
    active = true,
    class: className,
    ...rest
  }: Props = $props();

  const PADDING_PX = 6;
  const AXIS_HEIGHT_PX = 16;
  const BAR_FILL_RATIO = 0.74;
  const BAR_RADIUS_PX = 4;
  const BACKDROP_ALPHA = 0.55;
  const COMPARE_ALPHA = 0.5;
  const CURVE_FILL_ALPHA = 0.85;
  const CURVE_LINE_PX = 2.5;
  const GRID_ALPHA = 0.18;
  const AXIS_FONT_PX = 10;
  const MIN_BAR_HEIGHT_PX = 2;

  const axisLabels = $derived(axisMarks.map((hz) => formatHz(hz)));

  let canvas: HTMLCanvasElement | undefined = $state();
  let handle: CanvasViewHandle | undefined;

  let mainTarget = new Float32Array(0);
  let mainShown = new Float32Array(0);
  let compareTarget = new Float32Array(0);
  let compareShown = new Float32Array(0);
  let hasCompare = false;
  let primed = false;
  let cachedPalette: unknown;
  let axisFont = "";

  /** Copies input into preallocated buffers. Runs when the inputs change, not per frame. */
  function load() {
    if (mainTarget.length !== bands.length) {
      mainTarget = new Float32Array(bands.length);
      mainShown = new Float32Array(bands.length);
      primed = false;
    }
    for (let index = 0; index < bands.length; index++) mainTarget[index] = finiteDb(bands[index], minDb);

    hasCompare = compare !== null && compare.length > 0;
    const compareLength = hasCompare ? compare!.length : 0;
    if (compareTarget.length !== compareLength) {
      compareTarget = new Float32Array(compareLength);
      compareShown = new Float32Array(compareLength);
      primed = false;
    }
    for (let index = 0; index < compareLength; index++) compareTarget[index] = finiteDb(compare![index], minDb);
  }

  function smooth(shown: Float32Array, target: Float32Array, dtMs: number): boolean {
    let moving = false;
    for (let index = 0; index < target.length; index++) {
      if (!primed) shown[index] = target[index];
      const next = ballisticStep(shown[index], target[index], dtMs, SPECTRUM_ATTACK_MS, SPECTRUM_RELEASE_MS);
      if (next !== target[index]) moving = true;
      shown[index] = next;
    }
    return moving;
  }

  function drawBars(
    ctx: CanvasRenderingContext2D,
    levels: Float32Array,
    color: string,
    alpha: number,
    left: number,
    plotWidth: number,
    plotHeight: number,
  ) {
    const count = levels.length;
    const slot = plotWidth / count;
    const barWidth = slot * BAR_FILL_RATIO;
    const radius = Math.min(barWidth / 2, BAR_RADIUS_PX);
    ctx.globalAlpha = alpha;
    ctx.fillStyle = color;
    ctx.beginPath();
    for (let index = 0; index < count; index++) {
      const barHeight = Math.max(dbToNorm(levels[index], minDb, maxDb) * plotHeight, MIN_BAR_HEIGHT_PX);
      ctx.roundRect(left + index * slot + (slot - barWidth) / 2, plotHeight - barHeight, barWidth, barHeight, radius);
    }
    ctx.fill();
    ctx.globalAlpha = 1;
  }

  function drawCurve(
    ctx: CanvasRenderingContext2D,
    levels: Float32Array,
    color: string,
    fillAlpha: number,
    left: number,
    plotWidth: number,
    plotHeight: number,
    stroke: boolean,
  ) {
    const count = levels.length;
    const slot = plotWidth / count;
    ctx.beginPath();
    ctx.moveTo(left, plotHeight);
    let previousX = left;
    let previousY = plotHeight - dbToNorm(levels[0], minDb, maxDb) * plotHeight;
    ctx.lineTo(previousX, previousY);
    for (let index = 0; index < count; index++) {
      const x = left + (index + 0.5) * slot;
      const y = plotHeight - dbToNorm(levels[index], minDb, maxDb) * plotHeight;
      ctx.quadraticCurveTo(previousX, previousY, (previousX + x) / 2, (previousY + y) / 2);
      previousX = x;
      previousY = y;
    }
    ctx.lineTo(left + plotWidth, previousY);
    ctx.lineTo(left + plotWidth, plotHeight);
    ctx.closePath();
    ctx.globalAlpha = fillAlpha;
    ctx.fillStyle = color;
    ctx.fill();
    ctx.globalAlpha = 1;
    if (stroke) {
      ctx.strokeStyle = color;
      ctx.lineWidth = CURVE_LINE_PX;
      ctx.lineJoin = "round";
      ctx.stroke();
    }
  }

  function drawAxis(view: CanvasView, left: number, plotWidth: number, plotHeight: number) {
    const { ctx, palette } = view;
    if (cachedPalette !== palette) {
      cachedPalette = palette;
      axisFont = `${AXIS_FONT_PX}px ${palette.fontMono}`;
    }
    const span = Math.log(maxHz / minHz);
    ctx.font = axisFont;
    ctx.textAlign = "center";
    ctx.textBaseline = "middle";
    for (let index = 0; index < axisMarks.length; index++) {
      const x = left + (Math.log(axisMarks[index] / minHz) / span) * plotWidth;
      ctx.globalAlpha = GRID_ALPHA;
      ctx.fillStyle = palette.onSunkenSoft;
      ctx.fillRect(x - 0.5, 0, 1, plotHeight);
      ctx.globalAlpha = 1;
      ctx.fillText(axisLabels[index], x, plotHeight + AXIS_HEIGHT_PX / 2);
    }
  }

  function step(view: CanvasView, dtMs: number): boolean {
    const movingMain = smooth(mainShown, mainTarget, dtMs);
    const movingCompare = hasCompare ? smooth(compareShown, compareTarget, dtMs) : false;
    primed = true;

    const { ctx, palette, width, height } = view;
    const left = PADDING_PX;
    const plotWidth = width - PADDING_PX * 2;
    const plotHeight = axis ? height - AXIS_HEIGHT_PX : height - PADDING_PX;

    if (axis) drawAxis(view, left, plotWidth, plotHeight);

    if (variant === "bars") {
      if (mainShown.length > 0) {
        const slot = plotWidth / mainShown.length;
        const barWidth = slot * BAR_FILL_RATIO;
        ctx.globalAlpha = BACKDROP_ALPHA;
        ctx.fillStyle = palette.sunken2;
        ctx.beginPath();
        for (let index = 0; index < mainShown.length; index++) {
          ctx.roundRect(left + index * slot + (slot - barWidth) / 2, 0, barWidth, plotHeight, Math.min(barWidth / 2, BAR_RADIUS_PX));
        }
        ctx.fill();
        ctx.globalAlpha = 1;
      }
      if (hasCompare) drawBars(ctx, compareShown, palette.hues[compareHue].solid, COMPARE_ALPHA, left, plotWidth, plotHeight);
      if (mainShown.length > 0) drawBars(ctx, mainShown, palette.hues[hue].solid, 1, left, plotWidth, plotHeight);
    } else {
      if (hasCompare && compareShown.length > 0) {
        drawCurve(ctx, compareShown, palette.hues[compareHue].solid, COMPARE_ALPHA, left, plotWidth, plotHeight, false);
      }
      if (mainShown.length > 0) {
        drawCurve(ctx, mainShown, palette.hues[hue].solid, CURVE_FILL_ALPHA, left, plotWidth, plotHeight, true);
      }
    }

    return movingMain || movingCompare;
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
    void [variant, hue, compareHue, minDb, maxDb, axis, minHz, maxHz, axisLabels, active];
    load();
    handle?.kick();
  });
</script>

<div class={["spectrum", className]} {...rest}>
  <canvas bind:this={canvas}></canvas>
</div>

<style>
  .spectrum {
    width: var(--width, 100%);
    height: var(--height, 140px);
    background: var(--sunken);
    border-radius: var(--r-sm);
    overflow: hidden;
  }
  canvas {
    display: block;
    width: 100%;
    height: 100%;
  }
</style>

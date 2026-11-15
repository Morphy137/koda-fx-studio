<script lang="ts">
  // LED-matrix meter: rounded squares lit by level, green -> yellow -> orange -> red.
  // One channel is a single column (or row); several channels form a grid (for example spectrum bands).
  import type { HTMLAttributes } from "svelte/elements";
  import {
    ballisticStep,
    LED_ATTACK_MS,
    LED_HOLD_FALL_PER_S,
    LED_HOLD_MS,
    LED_RELEASE_MS,
    PeakHold,
    SETTLE_EPSILON,
  } from "./ballistics";
  import { attachCanvasView, type CanvasView, type CanvasViewHandle } from "./canvasView";
  import type { Hue } from "./hue";
  import { withMeterShape } from "./meterShape";
  import { clamp01 } from "./scales";

  interface Props extends Omit<HTMLAttributes<HTMLDivElement>, "children"> {
    /** One level per channel (a number is a single channel). Values are mapped from [min, max] to the full height. */
    levels?: number | ArrayLike<number>;
    min?: number;
    max?: number;
    /** Squares per channel along the meter. */
    segments?: number;
    orientation?: "vertical" | "horizontal";
    /** "zones" lights green / yellow / orange / red by height; a hue colours every square with it. */
    tone?: "zones" | Hue;
    /** Fractions (0..1 of the meter) where yellow, orange and red start. */
    stops?: [number, number, number];
    /** Keep a held square at each channel's recent maximum. */
    peakHold?: boolean;
    active?: boolean;
  }

  let {
    levels = 0,
    min = 0,
    max = 1,
    segments = 12,
    orientation = "vertical",
    tone = "zones",
    stops = [0.6, 0.8, 0.92],
    peakHold = false,
    active = true,
    class: className,
    style,
    ...rest
  }: Props = $props();

  const GAP_RATIO = 0.18;
  const CELL_RADIUS_RATIO = 0.28;
  const UNLIT_ALPHA = 0.2;
  const LIT_THRESHOLD = 0.02;

  let canvas: HTMLCanvasElement | undefined = $state();
  let handle: CanvasViewHandle | undefined;

  let targets = new Float32Array(1);
  let shown = new Float32Array(1);
  let holds: PeakHold[] = [];
  let primed = false;

  /** Copies the (reactive) input into the preallocated target buffer. Runs on input changes, not per frame. */
  function loadLevels() {
    const count = typeof levels === "number" ? 1 : levels.length;
    if (count !== targets.length || holds.length !== count) {
      targets = new Float32Array(count);
      shown = new Float32Array(count);
      holds = Array.from({ length: count }, () => new PeakHold(0, LED_HOLD_MS, LED_HOLD_FALL_PER_S));
      primed = false;
    }
    const span = max - min || 1;
    for (let channel = 0; channel < count; channel++) {
      const raw = typeof levels === "number" ? levels : levels[channel];
      targets[channel] = Number.isNaN(raw) ? 0 : clamp01((raw - min) / span);
    }
  }

  function segmentColor(view: CanvasView, fraction: number): string {
    if (tone !== "zones") return view.palette.hues[tone].solid;
    const { hues } = view.palette;
    if (fraction < stops[0]) return hues.green.solid;
    if (fraction < stops[1]) return hues.yellow.solid;
    if (fraction < stops[2]) return hues.orange.solid;
    return hues.red.solid;
  }

  function step(view: CanvasView, dtMs: number): boolean {
    const channels = targets.length;
    let moving = false;
    for (let channel = 0; channel < channels; channel++) {
      if (!primed) {
        shown[channel] = targets[channel];
        holds[channel].reset(targets[channel]);
      }
      shown[channel] = ballisticStep(shown[channel], targets[channel], dtMs, LED_ATTACK_MS, LED_RELEASE_MS);
      if (peakHold) {
        holds[channel].update(targets[channel], dtMs, 0);
        if (holds[channel].isMoving(targets[channel])) moving = true;
      }
      if (Math.abs(shown[channel] - targets[channel]) > SETTLE_EPSILON / 100) moving = true;
    }
    primed = true;

    const { ctx } = view;
    const vertical = orientation === "vertical";
    const acrossCount = channels;
    const alongCount = segments;
    const acrossSize = vertical ? view.width : view.height;
    const alongSize = vertical ? view.height : view.width;
    const acrossCell = acrossSize / (acrossCount + (acrossCount - 1) * GAP_RATIO);
    const alongCell = alongSize / (alongCount + (alongCount - 1) * GAP_RATIO);
    const cell = Math.min(acrossCell, alongCell);
    const gapAcross = acrossCount > 1 ? (acrossSize - cell * acrossCount) / (acrossCount - 1) : 0;
    const gapAlong = alongCount > 1 ? (alongSize - cell * alongCount) / (alongCount - 1) : 0;
    const radius = cell * CELL_RADIUS_RATIO;
    const acrossOffset = (acrossSize - (cell * acrossCount + gapAcross * (acrossCount - 1))) / 2;

    for (let channel = 0; channel < channels; channel++) {
      const lit = shown[channel] * alongCount;
      const heldSegment = peakHold ? Math.min(alongCount - 1, Math.floor(holds[channel].value * alongCount)) : -1;
      const across = acrossOffset + channel * (cell + gapAcross);
      for (let segment = 0; segment < alongCount; segment++) {
        const along = segment * (cell + gapAlong);
        const x = vertical ? across : along;
        const y = vertical ? alongSize - along - cell : across;
        const color = segmentColor(view, (segment + 0.5) / alongCount);
        ctx.fillStyle = color;
        ctx.beginPath();
        ctx.roundRect(x, y, cell, cell, radius);
        ctx.globalAlpha = UNLIT_ALPHA;
        ctx.fill();
        const amount = lit - segment > 1 ? 1 : lit - segment;
        const alpha = segment === heldSegment && amount < LIT_THRESHOLD ? 1 : amount;
        if (alpha > LIT_THRESHOLD) {
          ctx.globalAlpha = alpha > 1 ? 1 : alpha;
          ctx.fill();
        }
      }
    }
    ctx.globalAlpha = 1;
    return moving;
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
    void [min, max, segments, orientation, tone, stops, peakHold, active];
    loadLevels();
    handle?.kick();
  });
</script>

<div class={["led", orientation, className]} style={withMeterShape(style)} {...rest}>
  <canvas bind:this={canvas}></canvas>
</div>

<style>
  .led {
    background: var(--sunken);
    border-radius: var(--meter-radius);
    padding: var(--meter-inset);
    box-sizing: border-box;
  }
  .vertical {
    width: var(--width, 44px);
    height: var(--length, 160px);
  }
  .horizontal {
    width: var(--length, 200px);
    height: var(--height, 56px);
  }
  canvas {
    display: block;
    width: 100%;
    height: 100%;
  }
</style>

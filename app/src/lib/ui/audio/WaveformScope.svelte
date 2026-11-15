<script lang="ts">
  // Scrolling waveform envelope. The caller pushes min / max buckets (about 100 per second)
  // through `push` / `pushMany`; the component keeps the history ring and scrolls it smoothly.
  import type { HTMLAttributes } from "svelte/elements";
  import { attachCanvasView, type CanvasView, type CanvasViewHandle } from "./canvasView";
  import { withHue, type Hue } from "./hue";

  interface Props extends Omit<HTMLAttributes<HTMLDivElement>, "children"> {
    hue?: Hue;
    /** "lane" is the soft tinted lane of the reference; "sunken" is the dark display panel. */
    tone?: "lane" | "sunken";
    /** History length in buckets (must cover the widest expected display). */
    capacity?: number;
    /** Horizontal pixels per bucket: scroll speed is pixelsPerBucket x buckets per second. */
    pixelsPerBucket?: number;
    /** Nominal time between buckets; sets the scroll speed. */
    bucketMs?: number;
    /** Amplitude multiplier applied to buckets that are in -1..1. */
    gain?: number;
    /** Mirror the larger of |min| and |max| around the centre line (the reference look). */
    symmetric?: boolean;
    active?: boolean;
  }

  let {
    hue = "accent",
    tone = "lane",
    capacity = 2048,
    pixelsPerBucket = 2,
    bucketMs = 10,
    gain = 1,
    symmetric = true,
    active = true,
    class: className,
    style,
    ...rest
  }: Props = $props();

  const PADDING_PX = 8;
  const MIN_HALF_HEIGHT_PX = 1.25;
  const OUTLINE_PX = 2;
  /** Buckets the scroll may trail the data by before it speeds up to catch up. */
  const FREE_LAG_BUCKETS = 3;
  const CATCH_UP_PER_BUCKET = 0.25;
  /** After a long stall (hidden tab) the scroll jumps instead of racing. */
  const MAX_LAG_BUCKETS = 60;

  let canvas: HTMLCanvasElement | undefined = $state();
  let handle: CanvasViewHandle | undefined;

  let mins = new Float32Array(0);
  let maxs = new Float32Array(0);
  /** Buckets pushed so far. */
  let total = 0;
  /** Scroll position in buckets (<= total). */
  let shown = 0;
  let sizedFor = 0;

  function ensureBuffers() {
    if (sizedFor === capacity) return;
    sizedFor = capacity;
    mins = new Float32Array(capacity);
    maxs = new Float32Array(capacity);
    total = 0;
    shown = 0;
  }

  /** Appends one bucket (values nominally in -1..1). */
  export function push(min: number, max: number): void {
    ensureBuffers();
    const slot = total % capacity;
    mins[slot] = min;
    maxs[slot] = max;
    total++;
    handle?.kick();
  }

  /** Appends several buckets at once. */
  export function pushMany(minValues: ArrayLike<number>, maxValues: ArrayLike<number>): void {
    ensureBuffers();
    const count = Math.min(minValues.length, maxValues.length);
    for (let index = 0; index < count; index++) {
      const slot = total % capacity;
      mins[slot] = minValues[index];
      maxs[slot] = maxValues[index];
      total++;
    }
    handle?.kick();
  }

  export function clear(): void {
    ensureBuffers();
    mins.fill(0);
    maxs.fill(0);
    total = 0;
    shown = 0;
    handle?.kick();
  }

  /** Horizontal position of a bucket centre; the newest data sits at the right edge. */
  function xOf(index: number, width: number): number {
    return width - (shown - index - 0.5) * pixelsPerBucket;
  }

  function topAt(index: number, centerY: number, half: number): number {
    const slot = index % capacity;
    const amplitude = symmetric ? Math.max(Math.abs(mins[slot]), Math.abs(maxs[slot])) : maxs[slot];
    return centerY - Math.max(amplitude * gain * half, MIN_HALF_HEIGHT_PX);
  }

  function bottomAt(index: number, centerY: number, half: number): number {
    const slot = index % capacity;
    const amplitude = symmetric ? Math.max(Math.abs(mins[slot]), Math.abs(maxs[slot])) : -mins[slot];
    return centerY + Math.max(amplitude * gain * half, MIN_HALF_HEIGHT_PX);
  }

  function step(view: CanvasView, dtMs: number): boolean {
    ensureBuffers();
    let lag = total - shown;
    if (lag > MAX_LAG_BUCKETS) {
      shown = total - MAX_LAG_BUCKETS;
      lag = MAX_LAG_BUCKETS;
    }
    if (lag > 0) {
      const base = dtMs / bucketMs;
      const catchUp = 1 + Math.max(0, lag - FREE_LAG_BUCKETS) * CATCH_UP_PER_BUCKET;
      shown = Math.min(total, shown + base * catchUp);
    }

    const { ctx, palette, width, height } = view;
    const half = height / 2 - PADDING_PX;
    const centerY = height / 2;
    const newest = Math.min(total - 1, Math.ceil(shown) - 1);
    const oldest = Math.max(0, total - capacity, Math.floor(shown - width / pixelsPerBucket) - 1);

    if (newest >= oldest) {
      ctx.beginPath();
      let previousX = xOf(oldest, width);
      let previousY = topAt(oldest, centerY, half);
      ctx.moveTo(previousX, previousY);
      for (let index = oldest + 1; index <= newest; index++) {
        const x = xOf(index, width);
        const y = topAt(index, centerY, half);
        ctx.quadraticCurveTo(previousX, previousY, (previousX + x) / 2, (previousY + y) / 2);
        previousX = x;
        previousY = y;
      }
      ctx.lineTo(previousX, bottomAt(newest, centerY, half));
      previousY = bottomAt(newest, centerY, half);
      for (let index = newest - 1; index >= oldest; index--) {
        const x = xOf(index, width);
        const y = bottomAt(index, centerY, half);
        ctx.quadraticCurveTo(previousX, previousY, (previousX + x) / 2, (previousY + y) / 2);
        previousX = x;
        previousY = y;
      }
      ctx.closePath();
      ctx.fillStyle = palette.hues[hue].solid;
      ctx.strokeStyle = palette.hues[hue].solid;
      ctx.lineWidth = OUTLINE_PX;
      ctx.lineJoin = "round";
      ctx.fill();
      ctx.stroke();
    }

    return total - shown > 0;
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
    void [hue, tone, capacity, pixelsPerBucket, bucketMs, gain, symmetric, active];
    handle?.kick();
  });
</script>

<div class={["scope", tone, className]} style={withHue(hue, style)} {...rest}>
  <canvas bind:this={canvas}></canvas>
</div>

<style>
  .scope {
    width: var(--width, 100%);
    height: var(--height, 72px);
    border-radius: var(--r-md);
    overflow: hidden;
  }
  .lane {
    background: var(--h-soft);
  }
  .sunken {
    background: var(--sunken);
  }
  canvas {
    display: block;
    width: 100%;
    height: 100%;
  }
</style>

<script lang="ts">
  // Gain reduction in dB, growing downwards (vertical) or leftwards (horizontal) from zero.
  import type { HTMLAttributes } from "svelte/elements";
  import { ballisticStep, REDUCTION_ATTACK_MS, REDUCTION_RELEASE_MS } from "./ballistics";
  import { attachCanvasView, type CanvasView, type CanvasViewHandle } from "./canvasView";
  import { withHue, type Hue } from "./hue";
  import { clipInner, fillExtentPath, withMeterShape } from "./meterShape";
  import { clamp01 } from "./scales";

  interface Props extends Omit<HTMLAttributes<HTMLDivElement>, "children"> {
    /** Reduction in dB, 0 or positive. */
    reductionDb?: number;
    /** Reduction that fills the whole meter. */
    maxDb?: number;
    orientation?: "vertical" | "horizontal";
    hue?: Hue;
    /** Tick positions in dB of reduction. */
    marks?: number[];
    showValue?: boolean;
    /** Text for the numeric readout (digits by default). */
    format?: (db: number) => string;
    ariaLabel?: string;
    active?: boolean;
  }

  let {
    reductionDb = 0,
    maxDb = 24,
    orientation = "vertical",
    hue = "accent",
    marks = [6, 12, 18],
    showValue = false,
    format = (db: number) => db.toFixed(1),
    ariaLabel,
    active = true,
    class: className,
    style,
    ...rest
  }: Props = $props();

  const TICK_ALPHA = 0.45;
  const TICK_PX = 1;

  const vertical = $derived(orientation === "vertical");
  const text = $derived(format(reductionDb));

  let canvas: HTMLCanvasElement | undefined = $state();
  let handle: CanvasViewHandle | undefined;
  let shown = 0;
  let primed = false;

  function step(view: CanvasView, dtMs: number): boolean {
    const target = Number.isNaN(reductionDb) ? 0 : Math.max(0, reductionDb);
    if (!primed) {
      primed = true;
      shown = target;
    }
    shown = ballisticStep(shown, target, dtMs, REDUCTION_ATTACK_MS, REDUCTION_RELEASE_MS);

    const { ctx, palette, width, height } = view;
    const along = vertical ? height : width;
    const reductionLength = clamp01(shown / maxDb) * along;

    if (reductionLength > 0.5) {
      ctx.fillStyle = palette.hues[hue].solid;
      if (vertical) fillExtentPath(ctx, 0, 0, width, reductionLength);
      else fillExtentPath(ctx, width - reductionLength, 0, reductionLength, height);
      ctx.fill();
    }

    ctx.save();
    clipInner(ctx, width, height);
    ctx.globalAlpha = TICK_ALPHA;
    ctx.fillStyle = palette.onSunkenSoft;
    for (let index = 0; index < marks.length; index++) {
      const offset = clamp01(marks[index] / maxDb) * along;
      if (vertical) ctx.fillRect(0, offset - TICK_PX / 2, width, TICK_PX);
      else ctx.fillRect(width - offset - TICK_PX / 2, 0, TICK_PX, height);
    }
    ctx.globalAlpha = 1;
    ctx.restore();

    return shown !== target;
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
    void [reductionDb, maxDb, orientation, hue, marks, active];
    handle?.kick();
  });
</script>

<div
  class={["gr", orientation, className]}
  style={withMeterShape(withHue(hue, style))}
  role="meter"
  aria-label={ariaLabel}
  aria-valuemin={0}
  aria-valuemax={maxDb}
  aria-valuenow={reductionDb}
  aria-valuetext={text}
  {...rest}
>
  <div class="plate">
    <canvas bind:this={canvas}></canvas>
  </div>
  {#if showValue}
    <span class="value">{text}</span>
  {/if}
</div>

<style>
  .gr {
    display: flex;
    gap: var(--s-1);
    align-items: center;
  }
  .vertical {
    flex-direction: column;
    width: var(--thick, 14px);
    height: var(--length, 120px);
  }
  .horizontal {
    flex-direction: row;
    width: var(--length, 160px);
    height: var(--thick, 14px);
  }
  .plate {
    flex: 1;
    min-width: 0;
    min-height: 0;
    padding: var(--meter-inset);
    box-sizing: border-box;
    background: var(--sunken);
    border-radius: var(--meter-radius);
    align-self: stretch;
  }
  canvas {
    display: block;
    width: 100%;
    height: 100%;
  }
  .value {
    inline-size: 7ch;
    font-family: var(--font-mono);
    font-size: var(--fs-xs);
    font-variant-numeric: tabular-nums;
    color: var(--ink);
    text-align: right;
    white-space: nowrap;
  }
  .vertical .value {
    align-self: center;
    text-align: center;
  }
</style>

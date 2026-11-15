<script lang="ts">
  // Semicircular input gauge: green / yellow / red arc, a needle, and an optional "sweet spot" bracket.
  import type { HTMLAttributes } from "svelte/elements";
  import { arcPath, sweepAngle } from "./arc";
  import { clamp01, valueToNorm } from "./scales";

  interface Props extends Omit<HTMLAttributes<HTMLDivElement>, "children"> {
    value?: number;
    min?: number;
    max?: number;
    /** Green turns yellow at this value (default: 60 % of the range). */
    warnAt?: number;
    /** Yellow turns red at this value (default: 85 % of the range). */
    dangerAt?: number;
    /** Range highlighted as the target zone, in value units. */
    sweetSpot?: [number, number] | null;
    /** Arc sweep in degrees. */
    sweep?: number;
    /** Show the value in the hub. */
    showReadout?: boolean;
    /** Readout text (digits by default). */
    format?: (value: number) => string;
    ariaLabel?: string;
  }

  let {
    value = 0,
    min = -60,
    max = 0,
    warnAt,
    dangerAt,
    sweetSpot = null,
    sweep = 180,
    showReadout = true,
    format = (v: number) => v.toFixed(0),
    ariaLabel,
    class: className,
    ...rest
  }: Props = $props();

  const CENTER = 100;
  const ARC_RADIUS = 80;
  const SWEET_RADIUS = 97;
  const DEFAULT_WARN_FRACTION = 0.6;
  const DEFAULT_DANGER_FRACTION = 0.85;
  const TICK_OUTER = 91;
  const TICK_INNER = 69;

  const spec = $derived({ min, max });
  const norm = $derived(valueToNorm(value, spec));
  const warnNorm = $derived(clamp01(warnAt === undefined ? DEFAULT_WARN_FRACTION : valueToNorm(warnAt, spec)));
  const dangerNorm = $derived(
    clamp01(dangerAt === undefined ? DEFAULT_DANGER_FRACTION : valueToNorm(dangerAt, spec)),
  );
  const half = $derived(sweep / 2);

  const ringPath = $derived(arcPath(CENTER, CENTER, ARC_RADIUS, -half, half));
  const greenPath = $derived(arcPath(CENTER, CENTER, ARC_RADIUS, -half, sweepAngle(warnNorm, sweep)));
  const yellowPath = $derived(
    arcPath(CENTER, CENTER, ARC_RADIUS, sweepAngle(warnNorm, sweep), sweepAngle(dangerNorm, sweep)),
  );
  const redPath = $derived(arcPath(CENTER, CENTER, ARC_RADIUS, sweepAngle(dangerNorm, sweep), half));
  const sweetPath = $derived(
    sweetSpot
      ? arcPath(
          CENTER,
          CENTER,
          SWEET_RADIUS,
          sweepAngle(valueToNorm(sweetSpot[0], spec), sweep),
          sweepAngle(valueToNorm(sweetSpot[1], spec), sweep),
        )
      : null,
  );
  const needleAngle = $derived(sweepAngle(norm, sweep));
  const text = $derived(format(value));
</script>

<div
  class={["gauge", className]}
  role="meter"
  aria-label={ariaLabel}
  aria-valuemin={min}
  aria-valuemax={max}
  aria-valuenow={value}
  aria-valuetext={text}
  {...rest}
>
  <svg viewBox="0 0 200 150" aria-hidden="true" focusable="false">
    {#if sweetPath}
      <path class="sweet" d={sweetPath} />
    {/if}
    <path class="ring" d={ringPath} />
    <path class="zone ok" d={greenPath} />
    <path class="zone warn" d={yellowPath} />
    <path class="zone danger" d={redPath} />

    <circle class="hub-shadow" cx={CENTER} cy={CENTER + 4} r="44" />
    <circle class="hub" cx={CENTER} cy={CENTER} r="44" />

    <g class="needle" style:transform="rotate({needleAngle}deg)">
      <line class="tick-under" x1={CENTER} y1={CENTER - TICK_OUTER} x2={CENTER} y2={CENTER - TICK_INNER} />
      <line class="tick" x1={CENTER} y1={CENTER - TICK_OUTER} x2={CENTER} y2={CENTER - TICK_INNER} />
      <line class="pointer" x1={CENTER} y1={CENTER} x2={CENTER} y2={CENTER - 34} />
    </g>
    <circle class="pin" cx={CENTER} cy={CENTER} r="9" />

    {#if showReadout}
      <text class="readout" x={CENTER} y={CENTER + 36} text-anchor="middle">{text}</text>
    {/if}
  </svg>
</div>

<style>
  .gauge {
    width: var(--size, 220px);
    /* Needle lag is metering information, not decoration: it ignores the reduced-motion tokens. */
    --needle-lag: 90ms;
  }
  svg {
    display: block;
    width: 100%;
    height: auto;
    overflow: visible;
  }

  path {
    fill: none;
  }
  .ring {
    stroke: var(--sunken);
    stroke-width: 26;
    stroke-linecap: round;
  }
  .zone {
    stroke-width: 14;
    stroke-linecap: butt;
  }
  .ok {
    stroke: var(--ok);
  }
  .warn {
    stroke: var(--warn);
  }
  .danger {
    stroke: var(--danger);
  }
  .sweet {
    stroke: var(--ink);
    stroke-width: 5;
    stroke-linecap: round;
  }

  .hub-shadow {
    fill: var(--thumb-deep);
  }
  .hub {
    fill: var(--thumb);
  }
  .needle {
    transform-origin: 100px 100px;
    transition: transform var(--needle-lag) linear;
  }
  line {
    stroke-linecap: round;
  }
  .tick-under {
    stroke: var(--track);
    stroke-width: 9;
  }
  .tick {
    stroke: var(--thumb);
    stroke-width: 4;
  }
  .pointer {
    stroke: var(--track);
    stroke-width: 5;
  }
  .pin {
    fill: var(--track);
  }
  .readout {
    fill: var(--track);
    font-family: var(--font-mono);
    font-size: 17px;
    font-weight: 700;
    font-variant-numeric: tabular-nums;
  }
</style>

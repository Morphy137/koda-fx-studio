<script lang="ts">
  // Progress / value ring with centred content.
  import type { Snippet } from "svelte";
  import type { HTMLAttributes } from "svelte/elements";
  import { withHue, type Hue } from "./hue";
  import { valueToNorm } from "./scales";

  interface Props extends Omit<HTMLAttributes<HTMLDivElement>, "children"> {
    value?: number;
    min?: number;
    max?: number;
    hue?: Hue;
    /** Outer size as a CSS length. */
    size?: string;
    /** Ring thickness in viewBox units (the ring is 100 wide). */
    thickness?: number;
    ariaLabel?: string;
    /** Accessible value text (supplied by the caller). */
    valueText?: string;
    /** Centred content; receives the ring position as 0..1. */
    children?: Snippet<[number]>;
  }

  let {
    value = 0,
    min = 0,
    max = 100,
    hue = "accent",
    size = "96px",
    thickness = 12,
    ariaLabel,
    valueText,
    children,
    class: className,
    style,
    ...rest
  }: Props = $props();

  const CENTER = 50;
  const PATH_LENGTH = 100;
  /** Arcs shorter than this are hidden instead of drawn as a round-cap dot. */
  const MIN_VISIBLE = 0.3;

  const norm = $derived(valueToNorm(value, { min, max }));
  const radius = $derived(CENTER - thickness / 2);
  const length = $derived(norm * PATH_LENGTH);
</script>

<div
  class={["donut", className]}
  style={withHue(hue, `--size:${size}${style ? `;${style}` : ""}`)}
  role="meter"
  aria-label={ariaLabel}
  aria-valuemin={min}
  aria-valuemax={max}
  aria-valuenow={value}
  aria-valuetext={valueText}
  {...rest}
>
  <svg viewBox="0 0 100 100" aria-hidden="true" focusable="false">
    <circle class="track" cx={CENTER} cy={CENTER} r={radius} stroke-width={thickness} />
    <circle
      class="fill"
      cx={CENTER}
      cy={CENTER}
      r={radius}
      stroke-width={thickness}
      pathLength={PATH_LENGTH}
      style:stroke-dasharray="{length} {PATH_LENGTH * 2}"
      style:opacity={length < MIN_VISIBLE ? 0 : 1}
    />
  </svg>
  {#if children}
    <div class="content">{@render children(norm)}</div>
  {/if}
</div>

<style>
  .donut {
    position: relative;
    display: inline-block;
    width: var(--size);
    height: var(--size);
    color: var(--ink);
  }
  svg {
    display: block;
    width: 100%;
    height: 100%;
    transform: rotate(-90deg);
  }
  circle {
    fill: none;
  }
  .track {
    stroke: var(--track-off);
  }
  .fill {
    stroke: var(--h);
    stroke-linecap: round;
    transition:
      stroke-dasharray var(--dur-4) var(--ease-out),
      opacity var(--dur-2) var(--ease-out);
  }
  .content {
    position: absolute;
    inset: 0;
    display: grid;
    place-items: center;
    text-align: center;
    font-family: var(--font-display);
    font-size: calc(var(--size) * 0.22);
  }
</style>

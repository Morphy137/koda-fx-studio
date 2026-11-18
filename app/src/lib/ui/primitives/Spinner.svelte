<script lang="ts">
  import type { HTMLAttributes } from "svelte/elements";

  interface Props extends HTMLAttributes<HTMLSpanElement> {
    /** Pixel size of the ring. */
    size?: number;
    /** Accessible name; leave empty when the spinner sits inside a labelled control. */
    label?: string;
  }

  const DEFAULT_SIZE = 20;
  const RING_RADIUS = 9;
  const ARC_RATIO = 0.28;
  const CIRCUMFERENCE = 2 * Math.PI * RING_RADIUS;

  let { size = DEFAULT_SIZE, label, class: className, ...rest }: Props = $props();
</script>

<span
  class={["spinner", className]}
  role={label ? "status" : undefined}
  aria-label={label || undefined}
  aria-hidden={label ? undefined : true}
  style:width="{size}px"
  style:height="{size}px"
  {...rest}
>
  <svg viewBox="0 0 24 24" width={size} height={size} fill="none">
    <circle class="track" cx="12" cy="12" r={RING_RADIUS} />
    <circle
      class="arc"
      cx="12"
      cy="12"
      r={RING_RADIUS}
      stroke-dasharray="{CIRCUMFERENCE * ARC_RATIO} {CIRCUMFERENCE}"
    />
  </svg>
</span>

<style>
  .spinner {
    display: inline-flex;
    flex: none;
    color: inherit;
    animation: ui-spin var(--dur-loop) linear infinite;
  }

  circle {
    stroke: currentColor;
    stroke-width: 3.2;
    stroke-linecap: round;
  }

  .track {
    opacity: 0.25;
  }
</style>

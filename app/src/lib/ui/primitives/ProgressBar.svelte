<script lang="ts">
  import type { HTMLAttributes } from "svelte/elements";
  import { hueStyle, type Hue } from "../hue";

  interface Props extends Omit<HTMLAttributes<HTMLDivElement>, "children"> {
    value?: number;
    min?: number;
    max?: number;
    indeterminate?: boolean;
    hue?: Hue;
    size?: "sm" | "md" | "lg";
    /** Prints the value inside the fill (md and lg only). */
    showValue?: boolean;
    format?: (value: number) => string;
    /** Accessible name. */
    label?: string;
  }

  let {
    value = 0,
    min = 0,
    max = 100,
    indeterminate = false,
    hue = "accent",
    size = "md",
    showValue = false,
    format = (v: number) => `${Math.round(v)}%`,
    label,
    class: className,
    style,
    ...rest
  }: Props = $props();

  const fraction = $derived(max === min ? 0 : Math.min(1, Math.max(0, (value - min) / (max - min))));
</script>

<div
  class={["progress", size, indeterminate && "indeterminate", className]}
  role="progressbar"
  aria-label={label}
  aria-valuemin={min}
  aria-valuemax={max}
  aria-valuenow={indeterminate ? undefined : value}
  aria-valuetext={indeterminate ? undefined : format(value)}
  style="{hueStyle(hue)}--fraction: {fraction};{style ?? ''}"
  {...rest}
>
  <div class="well">
    <div class="fill">
      {#if showValue && !indeterminate && size !== "sm"}<span class="value">{format(value)}</span>{/if}
    </div>
  </div>
</div>

<style>
  .progress {
    --height: 16px;
    /* Same treatment as the audio meters: the fill sits inside the track with a uniform inset. */
    --inset: 3px;
    position: relative;
    height: var(--height);
    border-radius: var(--r-pill);
    background-color: var(--track-off);
    background-image: repeating-linear-gradient(
      135deg,
      transparent 0 5px,
      color-mix(in srgb, var(--ink) 12%, transparent) 5px 8px
    );
    overflow: hidden;
  }

  .sm {
    --height: 10px;
    --inset: 2px;
  }

  .lg {
    --height: 26px;
  }

  .well {
    position: absolute;
    inset: var(--inset);
    border-radius: var(--r-pill);
    overflow: hidden;
  }

  .fill {
    position: absolute;
    inset: 0;
    display: flex;
    align-items: center;
    padding-left: var(--s-3);
    border-radius: var(--r-pill);
    background: var(--c);
    color: var(--on-c);
    transform: translateX(calc((1 - var(--fraction)) * -100%));
    transition: transform var(--dur-4) var(--ease-out);
  }

  .indeterminate .fill {
    right: auto;
    width: 40%;
    transform: translateX(-100%);
    transition: none;
    animation: indeterminate var(--dur-loop) var(--ease-in-out) infinite;
  }

  .value {
    font-family: var(--font-mono);
    font-size: var(--fs-xs);
    font-weight: 700;
  }

  @keyframes indeterminate {
    to {
      transform: translateX(250%);
    }
  }
</style>
